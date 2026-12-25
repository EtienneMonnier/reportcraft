//! ReportCraft engine (L5): the session and the command registry.
//!
//! Everything is a command: the CLI, the MCP server and (later) the egui interface and the control
//! channel all call `Session::execute(id, params)`. Programmatic calls never open dialogs.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

// The web build reads no database, so it never fills the cache.
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub use reportcraft_core::base64;
mod cache;
mod cmd;
#[cfg(not(target_arch = "wasm32"))]
pub mod control;
#[cfg(not(target_arch = "wasm32"))]
pub mod pictures;
pub mod query_log;
pub mod sample;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use reportcraft_core::{Cancel, Error, RowSet};
use reportcraft_model::Report;
use serde_json::Value as Json;

pub use cache::QueryCache;
pub use cmd::{Access, CommandSpec, commands, find_command};

/// What a session may do beyond its own state. A person at the command line or in the app may do
/// everything; an MCP agent, by default, only what the user set up: saved connections, and no
/// external action without a person's confirmation (specification §11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// May open a database from a raw file path or connection string (else only saved ones).
    pub raw_sources: bool,
    /// May confirm external actions (print, save or delete a connection).
    pub external_actions: bool,
}

impl Policy {
    /// A person: everything.
    pub const PERSON: Policy = Policy { raw_sources: true, external_actions: true };
    /// An agent: saved connections only, external actions proposed but never confirmed.
    pub const AGENT: Policy = Policy { raw_sources: false, external_actions: false };
}

impl Default for Policy {
    fn default() -> Self {
        Policy::PERSON
    }
}
pub use query_log::{QueryLog, QueryLogEntry};

/// What a command can fail with: the core error, plus the engine's own cases.
#[derive(Debug, thiserror::Error, Clone, PartialEq)]
pub enum EngineError {
    #[error(transparent)]
    Core(#[from] Error),
    #[error("unknown command `{0}`")]
    UnknownCommand(String),
    #[error("bad parameters for `{command}`: {message}")]
    BadParams { command: String, message: String },
    #[error("{0} (the command was undone)")]
    Internal(String),
}

pub type EngineResult<T> = Result<T, EngineError>;

/// The open report, the rows it reads and the queries run so far.
#[derive(Debug, Clone)]
pub struct Session {
    pub report: Report,
    /// Shared, so copying the session (before each command, for the cache) doesn't copy rows.
    pub rows: Arc<RowSet>,
    /// When the rows were read (RFC 3339, local time); `None` in the web build.
    pub refreshed_at: Option<String>,
    /// Named datasets, read by subreports (loaded with `"dataset": name`).
    pub datasets: reportcraft_layout::Datasets,
    /// Results kept for loads that ask for them (`cacheSeconds`).
    pub cache: QueryCache,
    /// Kept when another report is opened: it belongs to the session, not the report.
    pub query_log: QueryLog,
    /// Raised through `cancel_handle` to stop the running command.
    cancel: Cancel,
    /// What the session may do beyond its own state (an MCP server narrows it).
    pub policy: Policy,
    /// Where image fields' relative paths are read, as set with `data.setPictureFolder`.
    pub picture_folder: Option<std::path::PathBuf>,
    /// The viewer's filters (`view.setFilter`): renders read only the rows they keep. Not part of
    /// the report: a dashboard's reader narrows it without changing it.
    pub filters: Vec<ViewFilter>,
    /// The picture folder of the saved connection the rows came from, when it has one.
    pub(crate) connection_pictures: Option<std::path::PathBuf>,
    /// Earlier report definitions, most recent last (`edit.undo`), and the ones undone
    /// (`edit.redo`).
    pub(crate) undo: Vec<Step>,
    pub(crate) redo: Vec<Step>,
    /// Saved connections, opened on first use (the user's settings and keychain unless a test
    /// gave others). Shared by clones, so a restored session keeps them.
    #[cfg(not(target_arch = "wasm32"))]
    connections: Arc<std::sync::Mutex<Option<reportcraft_connections::Connections>>>,
}

/// A viewer's filter: the rows whose `field` reads one of `values` (as the field's text, the way
/// a chart names its categories).
pub use reportcraft_layout::Filter as ViewFilter;

/// Most filters a view holds, and values one filter keeps (a bookmark's as well).
pub use reportcraft_model::{MAX_FILTER_VALUES, MAX_FILTERS};

/// Report definitions kept for undo.
pub const MAX_UNDO: usize = 100;

/// A report definition kept for undo or redo, and the name of the edit between it and the next
/// (a command's label, or what the caller named it: "Move element").
#[derive(Debug, Clone)]
pub(crate) struct Step {
    pub(crate) report: Report,
    pub(crate) name: String,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            report: Report::new("Untitled report"),
            rows: Arc::default(),
            refreshed_at: None,
            datasets: reportcraft_layout::Datasets::new(),
            cache: QueryCache::default(),
            query_log: QueryLog::default(),
            cancel: Cancel::default(),
            policy: Policy::PERSON,
            picture_folder: None,
            filters: Vec::new(),
            connection_pictures: None,
            undo: Vec::new(),
            redo: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            connections: Arc::default(),
        }
    }
}

impl Session {
    /// Runs one command. A panic that escapes a command is caught and the session restored as it
    /// was before the command: a last-resort guard, not a licence to panic.
    pub fn execute(&mut self, id: &str, params: &Json) -> EngineResult<Json> {
        self.execute_as(id, params, None)
    }

    /// `execute`, naming the edit it makes as its caller sees it ("Move element" rather than the
    /// command's "Element properties"), for the undo and redo menus; `None` keeps the label.
    pub fn execute_as(&mut self, id: &str, params: &Json, step: Option<&str>) -> EngineResult<Json> {
        let spec = find_command(id).ok_or_else(|| EngineError::UnknownCommand(id.to_owned()))?;
        let before = self.clone();
        let result = match catch_unwind(AssertUnwindSafe(|| (spec.run)(self, params))) {
            Ok(result) => result,
            Err(_) => {
                *self = before.clone();
                log::error!("command `{id}` panicked; session restored");
                Err(EngineError::Internal(format!("command `{id}` failed unexpectedly")))
            }
        };
        // A stop request ends with the command it was meant for.
        self.cancel.reset();
        // Any command that changed the report can be undone (undo and redo keep their own lists).
        if result.is_ok() && !matches!(id, "edit.undo" | "edit.redo") && self.report != before.report {
            if self.undo.len() == MAX_UNDO {
                self.undo.remove(0);
            }
            self.undo.push(Step { report: before.report, name: step.unwrap_or(spec.label).to_owned() });
            self.redo.clear();
        }
        result
    }

    /// The data, narrowed by the viewer's filters on its own fields (renders apply them after
    /// named formulas and subreport results, so they may name those too). A filter on a field the
    /// data doesn't have keeps every row here.
    pub fn shown_rows(&self) -> Arc<RowSet> {
        reportcraft_layout::filtered(&self.rows, &self.filters).map_or_else(|| Arc::clone(&self.rows), Arc::new)
    }

    /// How many edits can be undone and redone.
    pub fn history(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// The names of the edit the next undo takes back and of the one the next redo does again.
    pub fn step_names(&self) -> (Option<&str>, Option<&str>) {
        (self.undo.last().map(|s| s.name.as_str()), self.redo.last().map(|s| s.name.as_str()))
    }

    /// A handle another thread uses to stop the command running now (`Cancel::cancel`). The
    /// command fails with a `cancelled` error and, like any failed command, leaves the session as
    /// it was. The request is dropped when that command ends; raising it while no command runs
    /// stops the next one, so callers raise it only while a command is running.
    /// A session that uses these saved connections instead of the user's (tests, embedding).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_saved_connections(connections: reportcraft_connections::Connections) -> Self {
        Self { connections: Arc::new(std::sync::Mutex::new(Some(connections))), ..Self::default() }
    }

    /// Runs `f` on the saved connections, opening the user's on first use.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn with_connections<T>(
        &self,
        f: impl FnOnce(&mut reportcraft_connections::Connections) -> reportcraft_core::Result<T>,
    ) -> reportcraft_core::Result<T> {
        let mut guard = self.connections.lock().map_err(|_| Error::Io("saved connections are unavailable".into()))?;
        // The engine's own tests never touch the user's settings or keychain.
        let open = if cfg!(test) { reportcraft_connections::Connections::in_memory } else { reportcraft_connections::Connections::open_user };
        f(guard.get_or_insert_with(open))
    }

    /// Where image fields' relative paths are read: the folder set with `data.setPictureFolder`,
    /// else the one of the saved connection the rows came from.
    pub fn pictures(&self) -> Option<&std::path::Path> {
        self.picture_folder.as_deref().or(self.connection_pictures.as_deref())
    }

    /// The designer's interface language as last chosen, from the user's settings.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn saved_language(&self) -> Option<String> {
        self.with_connections(|c| Ok(c.language().map(str::to_owned))).ok().flatten()
    }

    /// Remembers the designer's interface language in the user's settings (`None`: the system's).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn save_language(&self, code: Option<&str>) -> reportcraft_core::Result<()> {
        self.with_connections(|c| c.set_language(code))
    }

    pub fn cancel_handle(&self) -> Cancel {
        self.cancel.clone()
    }

    /// The flag commands pass to long work.
    pub(crate) fn cancel(&self) -> &Cancel {
        &self.cancel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_command_survives_empty_params() {
        for spec in commands() {
            let mut s = Session::default();
            let _ = s.execute(spec.id, &json!({}));
            let _ = s.execute(spec.id, &Json::Null);
        }
    }

    #[test]
    fn a_page_fitted_to_its_content_renders_as_one_page() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        s.execute("report.setProperties", &json!({"page": {"fit_to_content": true}})).unwrap();
        let doc = s.execute("report.render", &json!({"format": "json"})).unwrap();
        let doc: reportcraft_layout::Document = serde_json::from_value(doc).unwrap();
        assert_eq!(doc.pages.len(), 1);
        assert_eq!(doc.width_mm, 210.0);
        let bottom = doc.pages.iter().flat_map(|p| &p.items).map(|i| i.y_mm + i.height_mm).fold(0.0, f64::max);
        assert!(bottom <= doc.height_mm && doc.height_mm - bottom < 20.0, "{bottom} in {}", doc.height_mm);
        assert!(s.execute("report.setProperties", &json!({"page": {"fit_to_content": true, "columns": 2}})).is_err(), "one column");
    }

    #[test]
    fn renders_pdf_as_base64_with_the_fonts_used() {
        if let Err(e) = reportcraft_pdf::Fonts::find() {
            assert!(std::env::var_os("CI").is_none(), "no font on CI: {e}");
            return;
        }
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let r = s.execute("report.render", &json!({"format": "pdf"})).unwrap();
        let bytes = base64::decode(r["pdfBase64"].as_str().unwrap()).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        assert_eq!(r["bytes"], json!(bytes.len()));
        assert_eq!(r["pages"], json!(1));
        assert!(r["fonts"]["regular"].as_str().is_some_and(|f| !f.is_empty()));
        let err = s.execute("report.render", &json!({"format": "rtf"})).unwrap_err().to_string();
        assert!(err.contains("html, pdf, xlsx, docx, csv or json"), "{err}");
    }

    #[test]
    fn unknown_command_is_an_error() {
        assert!(matches!(Session::default().execute("nope", &json!({})), Err(EngineError::UnknownCommand(_))));
    }

    #[test]
    fn sqlite_rows_feed_the_sample_report() {
        let dir = std::env::temp_dir().join(format!("reportcraft-engine-sqlite-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("rentals.db");
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute_batch(
                "CREATE TABLE r (branch TEXT, item TEXT, days INT, amount REAL);
                 INSERT INTO r VALUES ('Chambery', 'Tile cutter', 2, 64.0), ('Chambery', 'Pallet truck', 5, 110.0);",
            )
            .unwrap();
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let path = db.to_string_lossy();
        let loaded = s.execute("data.loadSqlite", &json!({"path": path, "query": "SELECT * FROM r"})).unwrap();
        assert_eq!(loaded["rows"], json!(2));
        let html = s.execute("report.render", &json!({})).unwrap()["html"].as_str().unwrap().to_owned();
        assert!(html.contains("Chambery") && html.contains("174"), "branch and its total are shown");
        let schema = s.execute("data.describeSqlite", &json!({"path": path})).unwrap();
        assert_eq!(schema["tables"][0]["name"], json!("r"));
        assert_eq!(schema["tables"][0]["columns"][2]["field_type"], json!("integer"));
        let table = s.execute("data.describeSqlite", &json!({"path": path, "table": "R"})).unwrap();
        assert_eq!(table["columns"].as_array().map(Vec::len), Some(4));
        let preview = s.execute("data.previewSqlite", &json!({"path": path, "table": "r", "limit": 1})).unwrap();
        assert_eq!(preview["rows"].as_array().map(Vec::len), Some(1));
        assert!(s.execute("data.describeSqlite", &json!({"path": path, "table": "missing"})).is_err());
        s.report.parameters.push(reportcraft_model::Parameter {
            kind: reportcraft_model::ParamType::Integer,
            required: true,
            ..reportcraft_model::Parameter::text("min_days", "", None)
        });
        let q = "SELECT * FROM r WHERE days >= :min_days";
        let bound = s.execute("data.loadSqlite", &json!({"path": path, "query": q, "params": {"min_days": 3}})).unwrap();
        assert_eq!(bound["rows"], json!(1), "only the 5-day rental");
        let missing = s.execute("data.loadSqlite", &json!({"path": path, "query": q}));
        assert!(matches!(missing, Err(EngineError::BadParams { .. })), "a required parameter the query uses");
        let typo = s.execute("data.loadSqlite", &json!({"path": path, "query": "SELECT * FROM r WHERE days >= :min_dayz"}));
        assert!(typo.unwrap_err().to_string().contains("doesn't declare"));
        s.execute("data.loadSqlite", &json!({"path": path, "query": "SELECT * FROM r"})).unwrap();
        let refused = s.execute("data.loadSqlite", &json!({"path": path, "query": "DELETE FROM r"}));
        assert!(refused.is_err());
        assert_eq!(s.rows.rows.len(), 2, "a refused command leaves the loaded rows as they were");

        let log = s.execute("data.queryLog", &json!({})).unwrap();
        let entries = log["entries"].as_array().unwrap();
        // Queries refused before running (missing parameter, undeclared name) never reach the database.
        assert_eq!(entries.len(), 4, "{log}");
        assert_eq!(entries[0]["rows"], json!(2));
        assert_eq!(entries[0]["source"], json!("sqlite"));
        assert_eq!(entries[0]["target"], json!(path));
        assert_eq!(entries[1]["values"], json!(["3"]), "bound values, in order");
        assert!(entries[1]["sql"].as_str().unwrap().contains("?1"), "the SQL as sent");
        assert!(entries[3]["error"].is_string() && entries[3].get("rows").is_none(), "a failed query is logged with its error");
        assert!(entries[3]["at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(s.execute("data.queryLog", &json!({"limit": 1})).unwrap()["entries"].as_array().map(Vec::len), Some(1));
        s.execute("file.new", &json!({})).unwrap();
        assert_eq!(s.query_log.len(), 4, "the log belongs to the session, not the report");
        assert_eq!(s.execute("data.clearQueryLog", &json!({})).unwrap()["cleared"], json!(4));
        assert!(s.query_log.is_empty());
    }

    #[test]
    fn a_running_load_stops_on_request_and_the_session_carries_on() {
        let dir = std::env::temp_dir().join(format!("reportcraft-engine-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("x.db");
        rusqlite::Connection::open(&db).unwrap().execute_batch("CREATE TABLE t (a INT); INSERT INTO t VALUES (1);").unwrap();
        let path = db.to_string_lossy();
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let handle = s.cancel_handle();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            handle.cancel();
        });
        let endless = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n";
        let stopped = s.execute("data.loadSqlite", &json!({"path": path, "query": endless}));
        stopper.join().unwrap();
        assert!(matches!(&stopped, Err(EngineError::Core(Error::Cancelled(_)))), "{stopped:?}");
        assert_eq!(s.rows.rows.len(), 7, "the sample rows are still loaded");
        assert!(s.query_log.last(1).next().unwrap().error.as_deref().unwrap().contains("stopped on request"));
        let next = s.execute("data.loadSqlite", &json!({"path": path, "query": "SELECT * FROM t"})).unwrap();
        assert_eq!(next["rows"], json!(1), "the request ended with the command it stopped");
        let tight = s.execute("data.loadSqlite", &json!({"path": path, "query": "SELECT printf('%.2000000c', 'x')", "maxMegabytes": 1}));
        assert!(tight.unwrap_err().to_string().contains("1 MiB"));
    }

    #[test]
    fn loads_reuse_cached_rows_only_when_asked() {
        let dir = std::env::temp_dir().join(format!("reportcraft-engine-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("x.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch("CREATE TABLE t (a INT); INSERT INTO t VALUES (1);").unwrap();
        let path = db.to_string_lossy();
        let mut s = Session::default();
        let load = |s: &mut Session, cache: u64| {
            s.execute("data.loadSqlite", &json!({"path": path, "query": "SELECT * FROM t", "cacheSeconds": cache})).unwrap()
        };
        let first = load(&mut s, 60);
        assert_eq!((first["rows"].clone(), first["fromCache"].clone()), (json!(1), json!(false)));
        assert!(first["refreshedAt"].is_string());
        conn.execute_batch("INSERT INTO t VALUES (2);").unwrap();
        let again = load(&mut s, 60);
        assert_eq!((again["rows"].clone(), again["fromCache"].clone()), (json!(1), json!(true)), "the cached rows, not the new one");
        assert_eq!(again["refreshedAt"], first["refreshedAt"], "and when they were read");
        let log = s.execute("data.queryLog", &json!({})).unwrap();
        assert_eq!(log["entries"][1]["fromCache"], json!(true));
        assert_eq!(log["entries"][0].get("fromCache"), None);
        assert_eq!(load(&mut s, 0)["rows"], json!(2), "no cacheSeconds: the database is read");
        let html = s.execute("report.render", &json!({}));
        assert!(html.unwrap()["refreshedAt"].is_string());
        assert_eq!(s.execute("data.clearCache", &json!({})).unwrap()["cleared"], json!(1));
        assert_eq!(load(&mut s, 60)["fromCache"], json!(false));
    }

    #[test]
    fn subreports_read_named_datasets() {
        let mut s = Session::default();
        let sub = json!({
            "x_mm": 0, "y_mm": 6, "width_mm": 100, "height_mm": 5,
            "content": {"kind": "subreport", "dataset": "lines", "links": [{"parent": "id", "child": "order_id"}],
                "report": {"format_version": 1, "title": "Lines",
                    "detail": {"height_mm": 5, "elements": [{"x_mm": 0, "y_mm": 0, "width_mm": 60, "height_mm": 5, "content": {"kind": "field", "field": "item"}}]}}}
        });
        let report = json!({"format_version": 1, "title": "Orders",
            "detail": {"height_mm": 12, "elements": [{"x_mm": 0, "y_mm": 0, "width_mm": 60, "height_mm": 5, "content": {"kind": "field", "field": "id"}}, sub]}});
        s.execute("report.load", &json!({"json": report.to_string()})).unwrap();
        s.execute("data.loadCsv", &json!({"csv": "id\n7\n8\n"})).unwrap();
        let missing = s.execute("report.validate", &json!({})).unwrap();
        assert!(missing["diagnostics"].to_string().contains("dataset `lines` is not loaded"), "{missing}");
        assert!(s.execute("report.render", &json!({})).unwrap_err().to_string().contains("lines"));
        let loaded = s.execute("data.loadCsv", &json!({"csv": "order_id,item\n7,Tent\n7,Stove\n9,Lamp\n", "dataset": "lines"})).unwrap();
        assert_eq!((loaded["dataset"].clone(), loaded["rows"].clone()), (json!("lines"), json!(3)));
        assert_eq!(s.rows.rows.len(), 2, "the report's own data is untouched");
        assert_eq!(s.execute("report.validate", &json!({})).unwrap()["errors"], json!(0));
        let html = s.execute("report.render", &json!({})).unwrap()["html"].as_str().unwrap().to_owned();
        assert!(html.contains("Tent") && html.contains("Stove") && !html.contains("Lamp"), "only order 7's lines");
        assert_eq!(s.execute("data.datasets", &json!({})).unwrap()["datasets"][0]["rows"], json!(3));
        assert!(s.execute("data.loadCsv", &json!({"csv": "a\n1\n", "dataset": "bad name"})).is_err());
        s.execute("file.new", &json!({})).unwrap();
        assert!(s.datasets.is_empty());
    }

    #[test]
    fn validate_checks_the_open_report_against_its_data() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let ok = s.execute("report.validate", &json!({})).unwrap();
        assert_eq!((ok["valid"].clone(), ok["errors"].clone(), ok["dataChecked"].clone()), (json!(true), json!(0), json!(true)));
        s.execute("data.loadCsv", &json!({"csv": "region,total\nNorth,3\n"})).unwrap();
        let bad = s.execute("report.validate", &json!({})).unwrap();
        assert_eq!(bad["valid"], json!(false));
        assert!(bad["diagnostics"].as_array().unwrap().iter().any(|d| d["location"] == json!("groups[0]")));
        let broken = s.execute("report.validate", &json!({"json": "{not json"})).unwrap();
        assert_eq!(broken["diagnostics"][0]["location"], json!("file"));
    }

    #[test]
    fn render_checks_typed_parameters() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        s.report.parameters.push(reportcraft_model::Parameter {
            kind: reportcraft_model::ParamType::Integer,
            required: true,
            ..reportcraft_model::Parameter::text("min_days", "Minimum days", None)
        });
        let listed = s.execute("report.parameters", &json!({})).unwrap();
        assert_eq!(listed["parameters"][1]["type"], json!("integer"));
        let missing = s.execute("report.render", &json!({}));
        assert!(matches!(missing, Err(EngineError::BadParams { .. })));
        let wrong = s.execute("report.render", &json!({"params": {"min_days": "three"}})).unwrap_err().to_string();
        assert!(wrong.contains("`three` is not a whole number"), "{wrong}");
        assert!(s.execute("report.render", &json!({"params": {"min_days": 3}})).is_ok(), "a JSON number is accepted");
        assert!(s.execute("report.render", &json!({"params": {"min_days": [3, 4]}})).is_err(), "one value only");
    }

    #[test]
    fn sample_renders_to_html() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let out = s.execute("report.render", &json!({"format": "html"})).unwrap();
        let html = out.get("html").and_then(Json::as_str).unwrap();
        assert!(html.contains("Lyon") && html.contains("1 / 1"));
    }

    #[test]
    fn odoo_sections_preview_as_titles_with_their_total() {
        let xml = r#"<odoo><template id="report_quote"><t t-foreach="docs" t-as="o"><table><tbody>
            <t t-foreach="o.line_ids" t-as="line"><tr>
              <t t-if="line.display_type == 'line_section'"><td t-field="line.name"/><td><span t-out="line.section_total()"/></td></t>
              <t t-else=""><td t-field="line.name"/><td t-field="line.price_subtotal"/></t>
            </tr></t></tbody></table></t></template></odoo>"#;
        let mut s = Session::default();
        s.execute("file.importQweb", &json!({"xml": xml})).unwrap();
        let html = s.execute("report.render", &json!({"format": "html"})).unwrap();
        let html = html.get("html").and_then(Json::as_str).unwrap();
        // Each document: its title line once, with the sum of the two products under it.
        assert_eq!(html.matches(">Name 1<").count(), 2, "{html}");
        assert_eq!(html.matches(">62.50<").count(), 2, "{html}");
        assert!(html.contains(">Name 2<") && html.contains(">37.50<"), "{html}");
    }

    #[test]
    fn a_qweb_template_imports_with_sample_rows_and_previews() {
        let xml = r#"<odoo><template id="report_order"><t t-call="web.html_container"><t t-foreach="docs" t-as="o">
            <div class="page"><h2>Order <span t-field="o.name"/></h2>
            <table><tbody><tr t-foreach="o.order_line" t-as="line"><td t-field="line.name"/><td class="text-end" t-field="line.price_total"/></tr></tbody></table>
            </div></t></t></template></odoo>"#;
        let mut s = Session::default();
        let out = s.execute("file.importQweb", &json!({"xml": xml})).unwrap();
        assert_eq!(out["title"], json!("report_order"));
        assert_eq!(out["rows"], json!(6));
        assert_eq!(out["diagnostics"], json!([]));
        let html = s.execute("report.render", &json!({"format": "html"})).unwrap();
        let html = html.get("html").and_then(Json::as_str).unwrap();
        // Two orders on two pages, three lines each, amounts with two decimals.
        assert!(html.contains("Order") && html.contains("Name 2") && html.contains("37.50"), "{html}");
        assert_eq!(html.matches("<div class=\"page\">").count(), 2);
        // The import is one undoable change; a bad file changes nothing.
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.report.title, "Untitled report");
        assert!(s.execute("file.importQweb", &json!({"xml": "<odoo/>"})).is_err());
        assert!(s.execute("file.importQweb", &json!({})).is_err());

        // A nested loop: its sample rows are loaded as the subreport's dataset.
        let nested = xml.replace("</tr></tbody>", "</tr><tr t-foreach=\"o.payment_ids\" t-as=\"pay\"><td t-field=\"pay.amount\"/></tr></tbody>");
        let out = s.execute("file.importQweb", &json!({"xml": nested})).unwrap();
        assert_eq!(
            out["datasets"],
            json!([{"name": "o_payment_ids", "columns": [{"name": "o.id", "field_type": "integer"}, {"name": "pay.amount", "field_type": "number"}], "rows": 4}])
        );
        let preview = s.execute("data.preview", &json!({"dataset": "o_payment_ids", "limit": 1})).unwrap();
        assert_eq!(preview["rows"], json!([[1, 10.0]]));
        assert!(s.execute("data.preview", &json!({"dataset": "nope"})).is_err());
        let html = s.execute("report.render", &json!({"format": "html"})).unwrap();
        let html = html.get("html").and_then(Json::as_str).unwrap();
        assert_eq!(html.matches(">20.00<").count(), 2, "each order's second payment: {html}");
    }

    #[test]
    fn formulas_are_tried_checked_and_rendered() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        s.report.formulas.push(reportcraft_model::FormulaField { name: "daily".into(), expression: "ROUND([amount] / [days], 2)".into() });
        let tried = s.execute("report.evaluateFormula", &json!({"expression": "[daily] & \" / day\"", "limit": 2})).unwrap();
        assert_eq!(tried["values"], json!(["45 / day", "230.17 / day"]));
        assert_eq!(tried["rows"], json!(7));
        let share = s.execute("report.evaluateFormula", &json!({"expression": "ROUND(SUM([daily]) / COUNT([daily]), 2)", "limit": 1})).unwrap();
        assert_eq!(share["values"], json!([87.77]));
        assert!(s.execute("report.evaluateFormula", &json!({"expression": "SUM("})).unwrap_err().to_string().contains("formula"));
        assert!(matches!(s.execute("report.evaluateFormula", &json!({})), Err(EngineError::BadParams { .. })));

        let formula = |e: &str| reportcraft_model::Element {
            x_mm: 120.0,
            y_mm: 0.5,
            width_mm: 30.0,
            height_mm: 5.0,
            style: Default::default(),
            content: reportcraft_model::Content::Formula { expression: e.into() },
            format: None,
            visible_if: None,
            background_formula: None,
            color_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        };
        s.report.detail.elements.push(formula("[daily] & \" €/d\""));
        let html = s.execute("report.render", &json!({})).unwrap()["html"].as_str().unwrap().to_owned();
        assert!(html.contains("230.17 €/d"), "{html}");
        s.report.detail.elements.push(formula("[dailly]"));
        let checked = s.execute("report.validate", &json!({})).unwrap();
        assert_eq!(checked["valid"], json!(false));
        assert!(checked["diagnostics"].to_string().contains("unknown field `dailly`"), "{checked}");
    }

    #[test]
    fn renders_xlsx_and_docx_as_base64() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        for (format, key) in [("xlsx", "xlsxBase64"), ("docx", "docxBase64")] {
            let r = s.execute("report.render", &json!({"format": format})).unwrap();
            let bytes = base64::decode(r[key].as_str().unwrap()).unwrap();
            assert!(bytes.starts_with(b"PK"), "{format} is a zip package");
            assert_eq!(r["bytes"], json!(bytes.len()));
            assert_eq!(r["pages"], json!(1));
        }
        let unknown = s.execute("report.render", &json!({"format": "odt"})).unwrap_err().to_string();
        assert!(unknown.contains("xlsx, docx"), "{unknown}");
    }

    #[test]
    fn exports_take_some_pages_only() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        // Two rows a page: four pages from the sample's seven rows.
        s.execute("report.setBand", &json!({"band": "detail", "rows_per_page": 2})).unwrap();
        let all = s.execute("report.render", &json!({"format": "json"})).unwrap();
        let count = all["pages"].as_array().map_or(0, Vec::len);
        assert!(count >= 3, "{count} pages");
        let some = s.execute("report.render", &json!({"format": "json", "pages": "2-3"})).unwrap();
        assert_eq!(some["pages"].as_array().map(Vec::len), Some(2));
        assert_eq!(some["pages"][0], all["pages"][1], "the second page, as in the whole report");
        let docx = s.execute("report.render", &json!({"format": "docx", "pages": "1, 3-"})).unwrap();
        assert_eq!(docx["pages"], json!(count - 1));
        let html = s.execute("report.render", &json!({"pages": "2"})).unwrap();
        assert_eq!(html["pages"], json!(1));
        // An empty range means every page; a spreadsheet has none to pick; a page past the end names none.
        assert_eq!(s.execute("report.render", &json!({"format": "docx", "pages": " "})).unwrap()["pages"], json!(count));
        assert!(s.execute("report.render", &json!({"format": "xlsx", "pages": "1"})).unwrap_err().to_string().contains("no pages"));
        assert!(s.execute("report.render", &json!({"pages": "99"})).unwrap_err().to_string().contains("names none"));
    }

    #[test]
    fn renders_say_when_a_barcode_is_too_fine_to_print() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let qr = json!({"band": "detail", "element": {"x_mm": 150, "y_mm": 0, "width_mm": 4, "height_mm": 4,
            "content": {"kind": "barcode", "symbology": "qr", "text": "https://example.com/rentals/2026/000123456"}}});
        s.execute("report.addElement", &qr).unwrap();
        let html = s.execute("report.render", &json!({})).unwrap();
        let warnings = html["warnings"].as_array().cloned().unwrap_or_default();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].as_str().is_some_and(|w| w.contains("Qr barcode")));
        let doc = s.execute("report.render", &json!({"format": "json"})).unwrap();
        assert_eq!(doc["warnings"], json!(warnings));
        let docx = s.execute("report.render", &json!({"format": "docx"})).unwrap();
        assert_eq!(docx["warnings"].get(0), warnings.first());
    }

    #[test]
    fn renders_and_prints_start_at_a_given_label() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        // Where the first detail row ("Scissor lift", Annecy's first) is drawn.
        let first_y = |r: &Json| {
            r["pages"][0]["items"].as_array().and_then(|i| i.iter().find(|i| i["text"] == json!("Scissor lift")).and_then(|i| i["y_mm"].as_f64()))
        };
        let plain = s.execute("report.render", &json!({"format": "json"})).unwrap();
        let skipped = s.execute("report.render", &json!({"format": "json", "skipLabels": 3})).unwrap();
        // One column: three rows' room is left before the first row, so everything moves down.
        let (before, after) = (first_y(&plain).unwrap_or(0.0), first_y(&skipped).unwrap_or(0.0));
        let row = s.report.detail.height_mm;
        assert!((after - before - 3.0 * row).abs() < 1e-6, "{before} then {after}");
        assert!(s.execute("report.render", &json!({"format": "xlsx", "skipLabels": 3})).unwrap_err().to_string().contains("label sheet"));
        assert!(s.execute("report.render", &json!({"skipLabels": -1})).is_err());
        assert!(s.execute("report.render", &json!({"skipLabels": 100_000})).unwrap_err().to_string().contains("first page holds"));
    }

    #[test]
    fn viewer_filters_narrow_every_render_without_changing_the_report() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let csv =
            |s: &mut Session| s.execute("report.render", &json!({"format": "csv", "dataOnly": true})).unwrap()["csv"].as_str().unwrap().to_owned();
        let all = csv(&mut s);
        assert!(all.contains("Grenoble") && all.contains("Annecy"));
        let (undo, report) = (s.history(), s.report.clone());
        let state = s.execute("view.setFilter", &json!({"field": "branch", "values": ["Lyon", "Annecy"]})).unwrap();
        assert_eq!((state["rows"].clone(), state["of"].clone()), (json!(5), json!(7)), "{state}");
        let some = csv(&mut s);
        assert!(!some.contains("Grenoble") && some.contains("Annecy") && some.contains("Lyon"), "{some}");
        // The page render too, and the report and its undo history stay as they were.
        let html = s.execute("report.render", &json!({"format": "html"})).unwrap()["html"].as_str().unwrap().to_owned();
        assert!(!html.contains("Grenoble"));
        assert_eq!((s.history(), &s.report), (undo, &report));
        // Two filters keep the rows both keep; numbers are matched as they are written.
        let state = s.execute("view.setFilter", &json!({"field": "days", "values": ["3", "4"]})).unwrap();
        assert_eq!(state["rows"], json!(2), "Lyon 3 days and Annecy 4 days: {state}");
        // [] removes a field's filter; a field the data doesn't have is ignored, and said.
        s.execute("view.setFilter", &json!({"field": "days", "values": []})).unwrap();
        let state = s.execute("view.setFilter", &json!({"field": "colour", "values": ["red"]})).unwrap();
        assert_eq!((state["rows"].clone(), state["ignored"].clone()), (json!(5), json!(["colour"])));
        assert!(s.execute("view.setFilter", &json!({"field": "branch", "values": [3]})).is_err(), "strings only");
        assert_eq!(s.execute("view.clearFilters", &json!({})).unwrap()["rows"], json!(7));
        // Another report starts unfiltered.
        s.execute("view.setFilter", &json!({"field": "branch", "values": ["Lyon"]})).unwrap();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        assert_eq!(s.execute("view.filters", &json!({})).unwrap()["filters"], json!([]));
    }

    #[test]
    fn bookmarks_save_the_viewer_s_filters_in_the_report_and_apply_them_back() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let rows = |state: Json| state["rows"].clone();
        s.execute("view.setFilter", &json!({"field": "branch", "values": ["Lyon", "Annecy"]})).unwrap();
        s.execute("view.setFilter", &json!({"field": "days", "from": 3})).unwrap();
        let kept = s.execute("view.filters", &json!({})).unwrap();
        // Saved in the report, as an edit that can be undone.
        let saved = s.execute("view.saveBookmark", &json!({"name": " Lyon & Annecy "})).unwrap();
        assert_eq!(saved["bookmarks"][0]["name"], "Lyon & Annecy");
        assert_eq!(s.report.bookmarks.first().map(|b| b.filters.clone()), Some(s.filters.clone()));
        assert_eq!(s.step_names().0, Some("Save filters as bookmark"));
        // Cleared, then applied by its name whatever the case: the same filters and rows.
        s.execute("view.clearFilters", &json!({})).unwrap();
        let state = s.execute("view.applyBookmark", &json!({"name": "lyon & ANNECY"})).unwrap();
        assert_eq!((rows(state.clone()), state["filters"].clone()), (rows(kept.clone()), kept["filters"].clone()));
        // Applying one changes the view, not the report: nothing to undo.
        assert_eq!(s.step_names().0, Some("Save filters as bookmark"));
        // Saved again under its name: replaced; without filters, it shows every row.
        s.execute("view.clearFilters", &json!({})).unwrap();
        s.execute("view.saveBookmark", &json!({"name": "LYON & annecy"})).unwrap();
        assert_eq!(s.report.bookmarks.len(), 1);
        s.execute("view.setFilter", &json!({"field": "branch", "values": ["Lyon"]})).unwrap();
        assert_eq!(rows(s.execute("view.applyBookmark", &json!({"name": "Lyon & Annecy"})).unwrap()), json!(7));
        // Unknown and blank names; a bookmark is removed, and back with undo.
        let unknown = s.execute("view.applyBookmark", &json!({"name": "nope"})).unwrap_err().to_string();
        assert!(unknown.contains("no bookmark `nope` (bookmarks: LYON & annecy)"), "{unknown}");
        assert!(s.execute("view.saveBookmark", &json!({"name": "  "})).is_err());
        assert!(s.execute("view.saveBookmark", &json!({})).is_err() && s.execute("view.applyBookmark", &json!({})).is_err());
        s.execute("view.removeBookmark", &json!({"name": "lyon & annecy"})).unwrap();
        assert!(s.report.bookmarks.is_empty());
        let none = s.execute("view.removeBookmark", &json!({"name": "x"})).unwrap_err().to_string();
        assert!(none.contains("the report has none"), "{none}");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.execute("view.bookmarks", &json!({})).unwrap()["bookmarks"][0]["name"], "LYON & annecy");
        // Kept in the report file.
        assert_eq!(s.execute("report.get", &json!({})).unwrap()["bookmarks"][0]["filters"], json!([]));
        // 64 at most: one more is refused, and the report stays as it was.
        for i in 1..reportcraft_model::MAX_BOOKMARKS {
            s.execute("view.saveBookmark", &json!({"name": format!("view {i}")})).unwrap();
        }
        let full = s.report.clone();
        assert!(s.execute("view.saveBookmark", &json!({"name": "one more"})).unwrap_err().to_string().contains("more than 64 bookmarks"));
        assert_eq!(s.report, full);
    }

    #[test]
    fn an_interactive_page_holds_the_report_and_a_view_for_each_click() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let chart = json!({"x_mm": 0, "y_mm": 0, "width_mm": 120, "height_mm": 50,
            "content": {"kind": "chart", "chart": "bar", "category": "branch", "value": "amount", "function": "sum"}});
        s.execute("report.addElement", &json!({"band": "report_footer", "element": chart})).unwrap();
        let page = s.execute("report.render", &json!({"format": "html", "interactive": true})).unwrap();
        // The report, then each of its three branches.
        assert_eq!((page["views"].clone(), page["pages"].clone()), (json!(4), json!(1)), "{}", page["warnings"]);
        let html = page["html"].as_str().unwrap();
        assert_eq!(html.matches("<section class=\"rc-view\"").count(), 4);
        // From the viewer's filters, shown above the page.
        s.execute("view.setFilter", &json!({"field": "branch", "values": ["Lyon"]})).unwrap();
        let filtered = s.execute("report.render", &json!({"format": "html", "interactive": true})).unwrap();
        assert!(filtered["html"].as_str().unwrap().contains("<span class=\"chip\">branch = Lyon</span>"));
        // HTML only, every page; a page without it has no script.
        for params in [
            json!({"format": "pdf", "interactive": true}),
            json!({"format": "html", "interactive": true, "pages": "1"}),
            json!({"format": "xlsx", "dataOnly": true, "interactive": true}),
        ] {
            assert!(s.execute("report.render", &params).is_err(), "{params}");
        }
        assert!(!s.execute("report.render", &json!({"format": "html"})).unwrap()["html"].as_str().unwrap().contains("<script"));
    }

    #[test]
    fn a_range_filter_keeps_the_rows_between_its_bounds() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let mut rows = |p: Json| s.execute("view.setFilter", &p).map(|state| (state["rows"].clone(), state["filters"].clone()));
        // Days 3 to 7, both kept: 3, 4, 5 and 7; numbers may be given as numbers.
        let (n, filters) = rows(json!({"field": "days", "from": "3", "to": 7})).unwrap();
        assert_eq!(n, json!(4));
        assert_eq!(filters, json!([{"field": "days", "values": [], "range": {"from": "3", "to": "7"}}]));
        // Open at one end; with values too (both must hold).
        assert_eq!(rows(json!({"field": "amount", "from": "400"})).unwrap().0, json!(2), "3 to 7 days, and 400 or more");
        assert_eq!(rows(json!({"field": "days", "values": ["3", "12"], "to": "9"})).unwrap().0, json!(1), "3 days, at 690.50");
        // Bounds are numbers or dates; neither values nor bounds removes the field's filter.
        for bad in [json!({"field": "days", "from": "soon"}), json!({"field": "days", "to": true}), json!({"field": "days", "values": "3"})] {
            assert!(rows(bad.clone()).is_err(), "{bad}");
        }
        assert_eq!(rows(json!({"field": "days", "from": " ", "to": null})).unwrap().0, json!(4), "the amount filter alone");
        assert_eq!(rows(json!({"field": "days", "from": "2026-01-01"})).unwrap().0, json!(0), "no day of rent is a date");
    }

    #[test]
    fn renders_the_detail_rows_as_csv() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let r = s.execute("report.render", &json!({"format": "csv", "dataOnly": true})).unwrap();
        let csv = r["csv"].as_str().unwrap();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 1 + r["rows"].as_u64().unwrap() as usize, "{csv}");
        assert_eq!(lines[0].split(',').count(), r["columns"].as_array().unwrap().len());
        assert_eq!(r["bytes"], json!(csv.len()));
        let semi = s.execute("report.render", &json!({"format": "csv", "dataOnly": true, "separator": ";"})).unwrap();
        assert!(semi["csv"].as_str().unwrap().lines().next().unwrap().contains(';'));
        for bad in
            [json!({"format": "csv"}), json!({"format": "csv", "dataOnly": true, "separator": "x"}), json!({"format": "pdf", "dataOnly": true})]
        {
            assert!(s.execute("report.render", &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn renders_the_detail_rows_as_an_xlsx_table() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let r = s.execute("report.render", &json!({"format": "xlsx", "dataOnly": true})).unwrap();
        assert_eq!(r["columns"], json!(["branch", "Item", "Days", "Amount"]), "the group field, then the page header's titles");
        assert_eq!(r["rows"], json!(s.rows.rows.len()));
        let bytes = base64::decode(r["xlsxBase64"].as_str().unwrap()).unwrap();
        assert!(bytes.starts_with(b"PK"));
        let err = s.execute("report.render", &json!({"format": "pdf", "dataOnly": true})).unwrap_err().to_string();
        assert!(err.contains("dataOnly"), "{err}");
    }

    #[test]
    fn print_says_what_it_would_send_until_confirmed() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        for (params, wrong) in [
            (json!({"copies": 0}), "copies"),
            (json!({"copies": 100}), "copies"),
            (json!({"duplex": "both"}), "duplex"),
            (json!({"printer": ""}), "printer"),
        ] {
            let err = s.execute("file.print", &params).unwrap_err().to_string();
            assert!(err.contains(wrong), "{err}");
        }
        if let Err(e) = reportcraft_pdf::Fonts::find() {
            assert!(std::env::var_os("CI").is_none(), "no font on CI: {e}");
            return;
        }
        let r = s.execute("file.print", &json!({"printer": "Office", "copies": 2, "duplex": "long", "grayscale": true, "pages": "1"})).unwrap();
        assert_eq!(r["submitted"], json!(false), "no `confirm`: nothing is printed");
        assert_eq!((r["pages"].clone(), r["of"].clone(), r["copies"].clone()), (json!(1), json!(1), json!(2)));
        #[cfg(unix)]
        {
            let command = r["command"].to_string();
            assert!(command.contains("\"lp\"") && command.contains("\"Office\"") && command.contains("two-sided-long-edge"), "{command}");
        }
        assert!(s.execute("file.print", &json!({"pages": "2-"})).unwrap_err().to_string().contains("none of the 1"));
        assert!(s.execute("file.printers", &json!({})).unwrap()["printers"].is_array());
    }

    #[test]
    fn saved_connections_are_used_by_name_and_keep_passwords_out_of_results() {
        let dir = std::env::temp_dir().join(format!("reportcraft-saved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("rentals.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch("CREATE TABLE rentals (branch TEXT, amount REAL); INSERT INTO rentals VALUES ('Lyon', 10), ('Paris', 5);").unwrap();
        drop(conn);
        let mut s = Session::with_saved_connections(reportcraft_connections::Connections::in_memory());
        let save = json!({"name": "local", "kind": "sqlite", "path": db.display().to_string()});
        let proposed = s.execute("data.saveConnection", &save).unwrap();
        assert_eq!(proposed["saved"], json!(false), "nothing changes without confirm");
        assert_eq!(s.execute("data.connections", &json!({})).unwrap()["connections"], json!([]));
        let mut confirmed = save.clone();
        confirmed["confirm"] = json!(true);
        assert_eq!(s.execute("data.saveConnection", &confirmed).unwrap()["saved"], json!(true));
        let pg = json!({"name": "odoo", "kind": "postgres", "host": "127.0.0.1", "port": 1, "user": "rc", "database": "x", "password": "hunter2", "confirm": true});
        s.execute("data.saveConnection", &pg).unwrap();
        let listed = s.execute("data.connections", &json!({})).unwrap();
        assert_eq!(listed["connections"][1]["target"], json!("rc@127.0.0.1:1/x"));
        assert_eq!(listed["connections"][1]["password"], json!(true));
        assert!(!listed.to_string().contains("hunter2"), "{listed}");

        let loaded = s.execute("data.loadSqlite", &json!({"saved": "local", "query": "SELECT * FROM rentals ORDER BY branch"})).unwrap();
        assert_eq!(loaded["rows"], json!(2));
        assert_eq!(s.execute("data.describeSqlite", &json!({"saved": "local"})).unwrap()["tables"][0]["name"], json!("rentals"));
        assert_eq!(s.execute("data.testConnection", &json!({"name": "local"})).unwrap()["tables"], json!(1));
        let wrong = s.execute("data.loadSqlite", &json!({"saved": "odoo", "query": "SELECT 1"})).unwrap_err().to_string();
        assert!(wrong.contains("not SQLite"), "{wrong}");
        // Nothing listens on port 1: the error and the query log name the server, never the password.
        let failed = s.execute("data.loadPostgres", &json!({"saved": "odoo", "query": "SELECT 1", "timeoutSeconds": 5})).unwrap_err().to_string();
        let log = s.execute("data.queryLog", &json!({})).unwrap().to_string();
        assert!(!failed.contains("hunter2") && !log.contains("hunter2"), "{failed} {log}");
        assert!(log.contains("rc@127.0.0.1:1/x"), "{log}");

        assert_eq!(s.execute("data.deleteConnection", &json!({"name": "odoo"})).unwrap()["deleted"], json!(false));
        assert_eq!(s.execute("data.deleteConnection", &json!({"name": "odoo", "confirm": true})).unwrap()["deleted"], json!(true));
        assert!(s.execute("data.loadPostgres", &json!({"saved": "odoo", "query": "SELECT 1"})).unwrap_err().to_string().contains("saved: local"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn image_fields_read_files_from_the_picture_folder_set_or_kept_by_the_connection() {
        let dir = std::env::temp_dir().join(format!("reportcraft-pictures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let filestore = dir.join("filestore");
        std::fs::create_dir_all(filestore.join("3f")).unwrap();
        let png = reportcraft_layout::pixels::encode_png(&reportcraft_layout::pixels::Rgba { width: 2, height: 1, pixels: vec![255; 8] }).unwrap();
        std::fs::write(filestore.join("3f/3f5a01"), &png).unwrap();
        let db = dir.join("odoo.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch("CREATE TABLE product (name TEXT, store_fname TEXT); INSERT INTO product VALUES ('Lift', '3f/3f5a01'), ('Saw', NULL), ('Drill', '../escape.png');")
            .unwrap();
        drop(conn);
        let mut s = Session::with_saved_connections(reportcraft_connections::Connections::in_memory());
        let image = json!({"band": "detail", "element": {"x_mm": 0, "y_mm": 0, "width_mm": 20, "height_mm": 10, "content": {"kind": "image", "field": "store_fname"}}});
        s.execute("report.addElement", &image).unwrap();
        let count = |s: &mut Session| s.execute("report.render", &json!({})).unwrap()["html"].as_str().unwrap().matches("<image ").count();
        // From a saved connection that keeps the filestore: one picture (no path, and a path
        // leading out of the folder, show none).
        let save =
            json!({"name": "odoo", "kind": "sqlite", "path": db.display().to_string(), "pictures": filestore.display().to_string(), "confirm": true});
        s.execute("data.saveConnection", &save).unwrap();
        assert_eq!(s.execute("data.connections", &json!({})).unwrap()["connections"][0]["pictures"], json!(filestore.display().to_string()));
        s.execute("data.loadSqlite", &json!({"saved": "odoo", "query": "SELECT * FROM product"})).unwrap();
        assert_eq!(s.pictures(), Some(filestore.as_path()));
        assert_eq!(count(&mut s), 1);
        // CSV rows don't come from the connection: no folder, no picture.
        s.execute("data.loadCsv", &json!({"csv": "name,store_fname\nLift,3f/3f5a01\n"})).unwrap();
        assert_eq!(s.pictures(), None);
        assert_eq!(count(&mut s), 0);
        // A folder set by hand; one that doesn't exist is refused; an agent can't set one.
        let set = s.execute("data.setPictureFolder", &json!({"path": filestore.display().to_string()})).unwrap();
        assert_eq!(set["from"], json!("set"));
        assert_eq!(count(&mut s), 1);
        assert!(s.execute("data.setPictureFolder", &json!({"path": dir.join("nope").display().to_string()})).is_err());
        assert_eq!(s.execute("data.setPictureFolder", &json!({})).unwrap()["folder"], json!(null));
        s.policy = Policy::AGENT;
        let refused = s.execute("data.setPictureFolder", &json!({"path": filestore.display().to_string()})).unwrap_err().to_string();
        assert!(refused.contains("saved connections only"), "{refused}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_report_keeps_its_connection_by_name_and_loads_its_own_data() {
        let dir = std::env::temp_dir().join(format!("reportcraft-bound-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("shop.db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE rentals (branch TEXT, item TEXT, days INTEGER, amount REAL);
             INSERT INTO rentals VALUES ('Lyon', 'Lift', 3, 90), ('Paris', 'Saw', 1, 20), ('Paris', 'Drill', 2, 30);
             CREATE TABLE notes (branch TEXT, note TEXT); INSERT INTO notes VALUES ('Paris', 'closed on Monday');",
        )
        .unwrap();
        drop(conn);
        let mut s = Session::with_saved_connections(reportcraft_connections::Connections::in_memory());
        s.execute("data.saveConnection", &json!({"name": "shop", "kind": "sqlite", "path": db.display().to_string(), "confirm": true})).unwrap();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let sample_rows = s.rows.rows.len();
        assert!(s.execute("data.loadReportData", &json!({})).unwrap_err().to_string().contains("no `data`"));

        let set = json!({"connection": "shop", "query": "SELECT * FROM rentals WHERE branch <> :period", "datasets": [{"name": "notes", "query": "SELECT * FROM notes"}]});
        assert_eq!(s.execute("report.setData", &set).unwrap()["saved"], json!(true));
        let loaded = s.execute("data.loadReportData", &json!({"params": {"period": "Lyon"}})).unwrap();
        assert_eq!((loaded["rows"].clone(), loaded["kind"].clone()), (json!(2), json!("sqlite")));
        assert_eq!(loaded["datasets"], json!([{"dataset": "notes", "rows": 1}]));
        assert_eq!(s.datasets.get("notes").map(|d| d.rows.len()), Some(1));
        // The file names the connection, never where it points.
        let file = s.execute("report.get", &json!({})).unwrap().to_string();
        assert!(file.contains("\"connection\":\"shop\"") && !file.contains("shop.db"), "{file}");
        let reopened = Report::from_json(&file).unwrap();
        assert_eq!(reopened.data.as_ref().map(|d| d.datasets.len()), Some(1));
        assert!(s.execute("report.render", &json!({"format": "html"})).is_ok());

        // A failing dataset query leaves the rows and datasets as they were.
        let broken =
            json!({"connection": "shop", "query": "SELECT * FROM rentals", "datasets": [{"name": "notes", "query": "SELECT * FROM missing"}]});
        s.execute("report.setData", &broken).unwrap();
        assert!(s.execute("data.loadReportData", &json!({})).is_err());
        assert_eq!(s.rows.rows.len(), 2, "rows from the last good load");
        assert_eq!(s.datasets.get("notes").map(|d| d.rows.len()), Some(1));

        // Another computer's name: a warning, and an error that says what to do; another saved
        // connection can stand in.
        s.execute("report.setData", &json!({"connection": "erp-prod", "query": "SELECT * FROM rentals"})).unwrap();
        let checked = s.execute("report.validate", &json!({})).unwrap().to_string();
        assert!(checked.contains("data.connection") && checked.contains("not saved on this computer"), "{checked}");
        assert!(s.execute("data.loadReportData", &json!({})).unwrap_err().to_string().contains("save it under that name"));
        assert_eq!(s.execute("data.loadReportData", &json!({"connection": "shop"})).unwrap()["rows"], json!(3));

        // An agent may load it (saved connections only); bad bindings are refused; undo and clear.
        s.policy = Policy::AGENT;
        assert!(s.execute("data.loadReportData", &json!({"connection": "shop"})).is_ok());
        for bad in [json!({"connection": "a b", "query": "SELECT 1"}), json!({"connection": "shop", "query": " "})] {
            assert!(s.execute("report.setData", &bad).is_err(), "{bad}");
        }
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.report.data.as_ref().map(|d| d.connection.as_str()), Some("shop"));
        s.execute("report.setData", &json!({"clear": true})).unwrap();
        assert!(s.report.data.is_none());
        assert!(sample_rows > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sqlserver_connections_are_saved_and_never_show_their_password() {
        let mut s = Session::with_saved_connections(reportcraft_connections::Connections::in_memory());
        let mssql = json!({"name": "erp", "kind": "sqlserver", "host": "127.0.0.1", "user": "rc", "database": "rent", "password": "hunter2", "confirm": true});
        assert_eq!(s.execute("data.saveConnection", &mssql).unwrap()["saved"], json!(true));
        let listed = s.execute("data.connections", &json!({})).unwrap();
        assert_eq!(listed["connections"][0]["kind"], json!("sqlserver"));
        assert_eq!(listed["connections"][0]["target"], json!("rc@127.0.0.1:1433/rent"), "port 1433 by default");
        // A port where nothing listens: the error and the log name the server, never the password.
        s.execute(
            "data.saveConnection",
            &json!({"name": "erp", "kind": "sqlserver", "host": "127.0.0.1", "port": 1, "user": "rc", "database": "rent", "confirm": true}),
        )
        .unwrap();
        let failed =
            s.execute("data.loadSqlServer", &json!({"saved": "erp", "query": "SELECT 1 AS one", "timeoutSeconds": 5})).unwrap_err().to_string();
        let log = s.execute("data.queryLog", &json!({})).unwrap().to_string();
        assert!(!failed.contains("hunter2") && !log.contains("hunter2"), "{failed} {log}");
        assert!(log.contains("rc@127.0.0.1:1/rent") && log.contains("sqlserver"), "{log}");
        assert!(s.execute("data.testConnection", &json!({"name": "erp"})).unwrap_err().to_string().contains("cannot connect"));
        // Wrong kinds and writing queries are refused before connecting.
        assert!(s.execute("data.loadPostgres", &json!({"saved": "erp", "query": "SELECT 1"})).unwrap_err().to_string().contains("not PostgreSQL"));
        let write = s.execute("data.loadSqlServer", &json!({"saved": "erp", "query": "DELETE FROM rentals"})).unwrap_err().to_string();
        assert!(write.contains("only queries that read"), "{write}");
        let bad_kind = s
            .execute("data.saveConnection", &json!({"name": "x", "kind": "oracle", "host": "h", "user": "u", "database": "d"}))
            .unwrap_err()
            .to_string();
        assert!(bad_kind.contains("sqlserver"), "{bad_kind}");
    }

    #[test]
    fn an_agent_session_uses_saved_connections_and_cannot_confirm_external_actions() {
        let mut s = Session::with_saved_connections(reportcraft_connections::Connections::in_memory());
        s.execute("data.saveConnection", &json!({"name": "local", "kind": "sqlite", "path": "/nonexistent/x.db", "confirm": true})).unwrap();
        s.policy = Policy::AGENT;
        for (id, params) in [
            ("data.loadSqlite", json!({"path": "/etc/passwd", "query": "SELECT 1"})),
            ("data.describeSqlite", json!({"path": "/etc/passwd"})),
            ("data.previewPostgres", json!({"connection": "host=evil", "table": "t"})),
            ("data.loadPostgres", json!({"connection": "host=evil", "query": "SELECT 1"})),
            ("data.loadSqlServer", json!({"connection": "Server=tcp:evil,1433", "query": "SELECT 1"})),
            ("data.describeSqlServer", json!({"connection": "Server=tcp:evil,1433"})),
            ("data.previewSqlServer", json!({"connection": "Server=tcp:evil,1433", "table": "t"})),
        ] {
            let err = s.execute(id, &params).unwrap_err().to_string();
            assert!(err.contains("saved connections only"), "{id}: {err}");
        }
        // A saved connection is fine (this one points nowhere, so the error is the file's).
        let err = s.execute("data.describeSqlite", &json!({"saved": "local"})).unwrap_err().to_string();
        assert!(!err.contains("saved connections only"), "{err}");
        // Proposing is fine; confirming is for a person.
        let proposed = json!({"name": "new", "kind": "sqlite", "path": "/tmp/y.db"});
        assert_eq!(s.execute("data.saveConnection", &proposed).unwrap()["saved"], json!(false));
        let mut confirmed = proposed.clone();
        confirmed["confirm"] = json!(true);
        assert!(s.execute("data.saveConnection", &confirmed).unwrap_err().to_string().contains("only a person"));
        assert!(s.execute("data.deleteConnection", &json!({"name": "local", "confirm": true})).unwrap_err().to_string().contains("only a person"));
        assert!(s.execute("file.print", &json!({"confirm": true})).unwrap_err().to_string().contains("only a person"));
        assert_eq!(s.execute("data.connections", &json!({})).unwrap()["connections"].as_array().map(Vec::len), Some(1));
        // Every command says what it touches.
        let external: Vec<&str> = commands().iter().filter(|c| c.access == Access::External).map(|c| c.id).collect();
        assert_eq!(external, ["file.print", "data.saveConnection", "data.deleteConnection"]);
    }

    #[test]
    fn reports_are_edited_by_commands_and_stay_valid() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let field =
            json!({"x_mm": 120, "y_mm": 0.5, "width_mm": 30, "height_mm": 5, "content": {"kind": "formula", "expression": "[amount] / [days]"}});
        let added = s.execute("report.addElement", &json!({"band": "detail", "element": field})).unwrap();
        let index = added["index"].as_u64().unwrap();
        assert!(matches!(s.report.detail.elements.last().map(|e| &e.content), Some(reportcraft_model::Content::Formula { .. })));
        let mut moved = field.clone();
        moved["x_mm"] = json!(100);
        s.execute("report.setElement", &json!({"band": "detail", "index": index, "element": moved})).unwrap();
        assert_eq!(s.report.detail.elements.last().map(|e| e.x_mm), Some(100.0));
        // Into the group footer: it goes last there.
        let r = s.execute("report.setElement", &json!({"band": "detail", "index": index, "element": moved, "move_to": "groups[0].footer"})).unwrap();
        assert_eq!(r["band"], json!("groups[0].footer"));
        let footer_len = s.report.groups[0].footer.elements.len();
        s.execute("report.removeElement", &json!({"band": "groups[0].footer", "index": footer_len - 1})).unwrap();
        assert_eq!(s.report.groups[0].footer.elements.len(), footer_len - 1);
        s.execute("report.setBand", &json!({"band": "detail", "height_mm": 7, "visible_if": "[days] > 2", "keep_with_next": true})).unwrap();
        assert_eq!((s.report.detail.height_mm, s.report.detail.visible_if.as_deref()), (7.0, Some("[days] > 2")));
        s.execute("report.setBand", &json!({"band": "detail", "visible_if": ""})).unwrap();
        assert!(s.report.detail.visible_if.is_none(), "an empty condition removes it");
        s.execute("report.setBand", &json!({"band": "detail", "page_break_after_if": "[days] > 9", "rows_per_page": 12})).unwrap();
        assert_eq!((s.report.detail.page_break_after_if.as_deref(), s.report.detail.rows_per_page), (Some("[days] > 9"), Some(12)));
        s.execute("report.setBand", &json!({"band": "detail", "page_break_after_if": null, "rows_per_page": null})).unwrap();
        assert_eq!((s.report.detail.page_break_after_if.as_deref(), s.report.detail.rows_per_page), (None, None));
        s.execute("report.setBand", &json!({"band": "detail", "hide_when_blank": true})).unwrap();
        assert!(s.report.detail.hide_when_blank);
        assert!(s.execute("report.setBand", &json!({"band": "detail", "rows_per_page": -1})).is_err());
        assert!(s.execute("report.setBand", &json!({"band": "detail", "rows_per_page": 0})).is_err(), "validation refuses 0");
        s.execute("report.setBand", &json!({"band": "page_header", "hide_on_first_page": true})).unwrap();
        assert!(s.report.page_header.hide_on_first_page);
        s.execute("report.setProperties", &json!({"title": "Rentals", "locale": "fr", "page": {"orientation": "landscape"}})).unwrap();
        assert_eq!((s.report.title.as_str(), s.report.locale.as_str(), s.report.page.size().0), ("Rentals", "fr", 297.0));
        s.execute("report.setProperties", &json!({"page": {"fit_to_content": true}})).unwrap();
        assert!(s.report.page.fit_to_content && s.report.page.orientation == reportcraft_model::Orientation::Landscape, "the rest of the page kept");
        s.execute("report.setProperties", &json!({"page": {"fit_to_content": false}})).unwrap();
        // An edit that would break the report changes nothing.
        let before = s.report.clone();
        for (id, params) in [
            ("report.setBand", json!({"band": "detail", "height_mm": 5000})),
            (
                "report.addElement",
                json!({"band": "detail", "element": {"x_mm": -1, "y_mm": 0, "width_mm": 1, "height_mm": 1, "content": {"kind": "text", "text": "x"}}}),
            ),
            (
                "report.addElement",
                json!({"band": "detail", "element": {"x_mm": 0, "y_mm": 0, "width_mm": 1, "height_mm": 1, "content": {"kind": "formula", "expression": "1 +"}}}),
            ),
            ("report.removeElement", json!({"band": "detail", "index": 99})),
            ("report.setElement", json!({"band": "nowhere", "index": 0, "element": field})),
            ("report.setProperties", json!({"page": {"margin_mm": 500}})),
        ] {
            assert!(s.execute(id, &params).is_err(), "{id} {params}");
            assert_eq!(s.report, before, "{id} left the report as it was");
        }
    }

    #[test]
    fn several_elements_are_changed_or_deleted_in_one_step() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let detail = s.report.detail.elements.clone();
        let footer = s.report.report_footer.elements.clone();
        let mut a = serde_json::to_value(&detail[0]).unwrap();
        let mut b = serde_json::to_value(&footer[0]).unwrap();
        a["x_mm"] = json!(1.5);
        b["y_mm"] = json!(2.0);
        let r = s
            .execute(
                "report.setElements",
                &json!({"elements": [{"band": "detail", "index": 0, "element": a}, {"band": "report_footer", "index": 0, "element": b}]}),
            )
            .unwrap();
        assert_eq!(r["changed"], json!(2));
        assert_eq!((s.report.detail.elements[0].x_mm, s.report.report_footer.elements[0].y_mm), (1.5, 2.0));
        // One step: one undo puts both back.
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!((&s.report.detail.elements, &s.report.report_footer.elements), (&detail, &footer));
        // Removed by their indexes before any goes, the same one twice counted once.
        let r = s
            .execute(
                "report.removeElements",
                &json!({"elements": [{"band": "detail", "index": 0}, {"band": "detail", "index": 2}, {"band": "detail", "index": 0}, {"band": "report_footer", "index": 0}]}),
            )
            .unwrap();
        assert_eq!(r["removed"], json!(3));
        assert_eq!(s.report.detail.elements, vec![detail[1].clone()].into_iter().chain(detail[3..].iter().cloned()).collect::<Vec<_>>());
        assert_eq!(s.report.report_footer.elements.len(), footer.len() - 1);
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.report.detail.elements, detail);
        // Added in the order given, each at the end of its band, and undone together.
        let r = s
            .execute(
                "report.addElements",
                &json!({"elements": [{"band": "detail", "element": a}, {"band": "report_footer", "element": b}, {"band": "detail", "element": b}]}),
            )
            .unwrap();
        let (d, f) = (detail.len(), footer.len());
        assert_eq!(r["elements"], json!([{"band": "detail", "index": d}, {"band": "report_footer", "index": f}, {"band": "detail", "index": d + 1}]));
        assert_eq!((s.report.detail.elements[d].x_mm, s.report.detail.elements[d + 1].y_mm), (1.5, 2.0));
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!((&s.report.detail.elements, &s.report.report_footer.elements), (&detail, &footer));
        // One bad item and nothing changes.
        let before = s.report.clone();
        let many = vec![json!({"band": "detail", "index": 0}); 5_000];
        for (id, params) in [
            (
                "report.setElements",
                json!({"elements": [{"band": "detail", "index": 0, "element": a}, {"band": "detail", "index": 99, "element": a}]}),
            ),
            ("report.setElements", json!({"elements": [{"band": "detail", "index": 0}]})),
            ("report.addElements", json!({"elements": [{"band": "detail", "element": a}, {"band": "nowhere", "element": a}]})),
            ("report.addElements", json!({"elements": [{"band": "detail", "element": a}, {"band": "detail"}]})),
            ("report.removeElements", json!({"elements": [{"band": "detail", "index": 0}, {"band": "nowhere", "index": 0}]})),
            ("report.removeElements", json!({"elements": "detail"})),
            ("report.removeElements", json!({"elements": many})),
        ] {
            assert!(s.execute(id, &params).is_err(), "{id} {params}");
            assert_eq!(s.report, before);
        }
    }

    #[test]
    fn selected_elements_line_up_and_space_out_in_one_step() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        // Three detail elements and one of the report footer, at different places and sizes.
        let picked = [("detail", 0), ("detail", 1), ("detail", 2), ("report_footer", 0)];
        for (n, (band, index)) in picked.iter().enumerate() {
            let e = &mut s.report.band_mut(band).unwrap().elements[*index];
            let n = n as f64;
            (e.x_mm, e.y_mm, e.width_mm, e.height_mm) = (5.0 + 37.0 * n, 0.5 + 1.5 * n, 30.0 - 7.0 * n, 3.0 + n);
        }
        let start = s.report.clone();
        let all = |s: &Session| picked.map(|(band, index)| s.report.bands().into_iter().find(|(n, _)| n == band).unwrap().1.elements[index].clone());
        let items: Vec<Json> = picked.iter().map(|(band, index)| json!({"band": band, "index": index})).collect();
        let before = all(&s);
        let low = before.iter().map(|e| e.x_mm).fold(f64::INFINITY, f64::min);
        let high = before.iter().map(|e| e.x_mm + e.width_mm).fold(0.0, f64::max);
        let near = |a: f64, b: f64| (a - b).abs() < 0.002;
        // Left, right and centre: across the bands, on the selection's outer edges or its middle.
        for (edge, point, want) in [
            ("left", Box::new(|e: &reportcraft_model::Element| e.x_mm) as Box<dyn Fn(&reportcraft_model::Element) -> f64>, low),
            ("right", Box::new(|e: &reportcraft_model::Element| e.x_mm + e.width_mm), high),
            ("center", Box::new(|e: &reportcraft_model::Element| e.x_mm + e.width_mm / 2.0), (low + high) / 2.0),
        ] {
            let r = s.execute("report.alignElements", &json!({"elements": items, "edge": edge})).unwrap();
            assert!(r["changed"].as_u64().unwrap() >= 3, "{edge}: {r}");
            assert!(all(&s).iter().all(|e| near(point(e), want)), "{edge}: {:?}", all(&s));
            assert!(all(&s).iter().zip(&before).all(|(e, b)| e.y_mm == b.y_mm && e.width_mm == b.width_mm), "{edge} moves across only");
            s.execute("edit.undo", &json!({})).unwrap();
            assert_eq!(s.report, start, "{edge} is one step");
        }
        // Top and bottom: in each element's own band.
        s.execute("report.alignElements", &json!({"elements": items, "edge": "top"})).unwrap();
        let top = before.iter().map(|e| e.y_mm).fold(f64::INFINITY, f64::min);
        assert!(all(&s).iter().all(|e| near(e.y_mm, top)));
        s.report = start.clone();
        s.execute("report.alignElements", &json!({"elements": items, "edge": "bottom"})).unwrap();
        let bottom = before.iter().map(|e| e.y_mm + e.height_mm).fold(0.0, f64::max);
        assert!(all(&s).iter().all(|e| near(e.y_mm + e.height_mm, bottom)));
        s.report = start.clone();
        // Spaced out across: the outer edges stay, the gaps between neighbours are equal.
        s.execute("report.distributeElements", &json!({"elements": items, "axis": "horizontal"})).unwrap();
        let mut after = all(&s).to_vec();
        after.sort_by(|a, b| a.x_mm.total_cmp(&b.x_mm));
        let gaps: Vec<f64> = after.windows(2).map(|w| w[1].x_mm - (w[0].x_mm + w[0].width_mm)).collect();
        assert!(near(after[0].x_mm, low) && near(after[3].x_mm + after[3].width_mm, high), "{after:?}");
        assert!(gaps.iter().all(|g| near(*g, gaps[0])) && gaps[0] > 0.0, "{gaps:?}");
        assert!(all(&s).iter().zip(&before).all(|(e, b)| e.y_mm == b.y_mm), "across only");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.report, start);
        // Too few elements, or an unknown edge, axis or element: an error and nothing changes.
        for (id, params) in [
            ("report.alignElements", json!({"elements": [items[0], items[0]], "edge": "left"})),
            ("report.alignElements", json!({"elements": items, "edge": "centre"})),
            ("report.alignElements", json!({"elements": [items[0], {"band": "detail", "index": 99}], "edge": "left"})),
            ("report.distributeElements", json!({"elements": [items[0], items[1]], "axis": "horizontal"})),
            ("report.distributeElements", json!({"elements": items, "axis": "diagonal"})),
        ] {
            assert!(s.execute(id, &params).is_err(), "{id} {params}");
            assert_eq!(s.report, start);
        }
        // Elements wider together than the room between the outer edges overlap, each within them.
        for (n, width) in [1.0, 100.0, 100.0].into_iter().enumerate() {
            let e = &mut s.report.detail.elements[n];
            (e.x_mm, e.width_mm) = (50.0, width);
        }
        s.execute("report.distributeElements", &json!({"elements": &items[..3], "axis": "horizontal"})).unwrap();
        let inside = |e: &reportcraft_model::Element| e.x_mm > 49.99 && e.x_mm + e.width_mm < 150.01;
        assert!(s.report.detail.elements[..3].iter().all(inside), "{:?}", &s.report.detail.elements[..3]);
    }

    #[test]
    fn report_edits_are_undone_and_redone() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let sample = s.report.clone();
        s.execute("report.setProperties", &json!({"title": "One"})).unwrap();
        s.execute("report.setProperties", &json!({"title": "Two"})).unwrap();
        // Read-only commands, loads that leave the report alone and refused edits aren't history.
        s.execute("report.validate", &json!({})).unwrap();
        s.execute("data.loadCsv", &json!({"csv": "branch,amount\nLyon,1\n"})).unwrap();
        let _ = s.execute("report.setBand", &json!({"band": "detail", "height_mm": 9000}));
        assert_eq!(s.history(), (3, 0), "the sample, One, Two");
        // Each step is named after its command, or as its caller names it.
        assert_eq!(s.step_names(), (Some("Report properties"), None));
        s.execute_as("report.setProperties", &json!({"title": "Two"}), Some("Rename")).unwrap();
        assert_eq!(s.step_names(), (Some("Report properties"), None), "no change, no step");
        let undone = s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(undone["step"], "Report properties");
        assert_eq!(s.step_names(), (Some("Report properties"), Some("Report properties")));
        assert_eq!(s.report.title, "One");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(s.report.title, "Rentals by branch");
        s.execute("edit.redo", &json!({})).unwrap();
        assert_eq!(s.report.title, "One");
        // A new edit forgets what was undone.
        s.execute("report.setProperties", &json!({"title": "Three"})).unwrap();
        assert!(s.execute("edit.redo", &json!({})).unwrap_err().to_string().contains("nothing to redo"));
        s.execute_as("report.setProperties", &json!({"title": "Four"}), Some("Rename")).unwrap();
        assert_eq!(s.step_names().0, Some("Rename"));
        assert_eq!(s.execute("edit.undo", &json!({})).unwrap()["step"], "Rename");
        assert_eq!(s.execute("edit.redo", &json!({})).unwrap()["step"], "Rename");
        s.execute("edit.undo", &json!({})).unwrap();
        for _ in 0..3 {
            s.execute("edit.undo", &json!({})).unwrap();
        }
        assert_ne!(s.report, sample, "back before the sample: the untitled report");
        assert!(s.execute("edit.undo", &json!({})).unwrap_err().to_string().contains("nothing to undo"));
        // The history is bounded.
        for i in 0..(MAX_UNDO + 20) {
            s.execute("report.setProperties", &json!({"title": format!("t{i}")})).unwrap();
        }
        assert_eq!(s.history().0, MAX_UNDO);
    }

    #[test]
    fn groups_sort_formulas_and_parameters_are_replaced_and_checked() {
        let mut s = Session::default();
        s.execute("file.openSample", &json!({"name": "rentals"})).unwrap();
        let mut groups = serde_json::to_value(&s.report.groups).unwrap();
        groups[0]["page_break_before"] = json!(true);
        groups[0]["restart_page_numbers"] = json!(true);
        groups[0]["min_rows"] = json!(2);
        let r = s
            .execute(
                "report.setStructure",
                &json!({
                    "groups": groups,
                    "sort": [{"field": "amount", "descending": true}],
                    "formulas": [{"name": "daily", "expression": "[amount] / [days]"}],
                    "parameters": [{"name": "min", "type": "number", "default": "100"}]
                }),
            )
            .unwrap();
        assert_eq!(r, json!({"groups": 1, "sort": 1, "formulas": 1, "parameters": 1}));
        assert!(s.report.groups[0].page_break_before && !s.report.groups[0].header.elements.is_empty(), "the bands came along");
        assert!(s.report.groups[0].restart_page_numbers);
        assert_eq!(s.report.groups[0].min_rows, Some(2));
        let before = s.report.clone();
        let mut none_kept = serde_json::to_value(&s.report.groups).unwrap();
        none_kept[0]["min_rows"] = json!(0);
        assert!(s.execute("report.setStructure", &json!({"groups": none_kept})).is_err(), "validation refuses 0 rows");
        assert!(s.execute("report.setStructure", &json!({"formulas": [{"name": "a", "expression": "[a] + 1"}]})).is_err(), "a circle");
        assert!(s.execute("report.setStructure", &json!({"sort": "amount"})).is_err());
        assert_eq!(s.report, before);
        s.execute("report.setStructure", &json!({"groups": []})).unwrap();
        assert!(s.report.groups.is_empty());
    }
}
