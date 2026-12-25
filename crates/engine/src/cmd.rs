//! The command registry. A command is an id, a label, its menu path, a parameter description
//! and `run`. Ids follow the menus (`file.open`, `data.loadCsv`, `report.render`) plus primitives.

use reportcraft_core::RowSet;
use reportcraft_data::{CsvSource, DataSource};
use reportcraft_layout::{Params, to_html};
use reportcraft_model::Report;
use serde_json::{Value as Json, json};

use crate::{EngineError, EngineResult, Session, sample};

pub struct CommandSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub menu: &'static str,
    /// Parameters, as shown by `reportcraft-cli commands` and the MCP tool list.
    pub params: &'static str,
    /// What the command touches, for tools that must tell reads from actions (MCP annotations).
    pub access: Access,
    pub run: fn(&mut Session, &Json) -> EngineResult<Json>,
}

/// What a command touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Reads the session or a database; changes nothing.
    Read,
    /// Changes the session (the open report, the loaded data), nothing outside it.
    Edit,
    /// Acts outside the application (prints, writes the user's settings or keychain). Such
    /// commands do nothing without `"confirm": true`, which an agent session may not give.
    External,
}

static COMMANDS: &[CommandSpec] = &[
    CommandSpec { id: "file.new", label: "New report", menu: "File", params: r#"{"title"?: string}"#, access: Access::Edit, run: file_new },
    CommandSpec {
        id: "file.openSample",
        label: "Open sample",
        menu: "File",
        params: r#"{"name": "rentals"}"#,
        access: Access::Edit,
        run: file_open_sample,
    },
    CommandSpec { id: "file.printers", label: "Printers", menu: "File", params: "{}", access: Access::Read, run: file_printers },
    CommandSpec {
        id: "file.print",
        label: "Print",
        menu: "File",
        params: r#"{"confirm"?: boolean (send the job; without it nothing is printed and the result says what would be), "printer"?: string (default: the system default printer), "copies"?: integer (1 to 99), "collate"?: boolean (default true), "duplex"?: "off" | "long" | "short" (default: the printer's), "grayscale"?: boolean, "fit"?: boolean (shrink to the printer's paper; default: exact size), "pages"?: string ("1-3,5", "8-"), "skipLabels"?: integer (label positions already used on the first sheet), "params"?: {name: value or [values]}, "timeoutSeconds"?: integer}"#,
        access: Access::External,
        run: file_print,
    },
    CommandSpec {
        id: "report.load",
        label: "Load report definition",
        menu: "File",
        params: r#"{"json": string (a report definition)}"#,
        access: Access::Edit,
        run: report_load,
    },
    CommandSpec {
        id: "file.importQweb",
        label: "Import QWeb template",
        menu: "File",
        params: r#"{"xml": string (an Odoo QWeb template file), "template"?: string (its id; default: the file's last template), "connection"?: string (a saved PostgreSQL connection to an Odoo database: the report gets queries reading it, filtered by its `ids` parameter), "model"?: string (the model printed, e.g. account.move; default: the file's report action), "lines"?: string (the field the lines come from, when the template loops over Python), "lang"?: string (translated fields' language, e.g. fr_FR; default en_US)}"#,
        access: Access::Edit,
        run: file_import_qweb,
    },
    CommandSpec { id: "report.get", label: "Report definition", menu: "Report", params: "{}", access: Access::Read, run: report_get },
    CommandSpec {
        id: "data.loadCsv",
        label: "Load CSV data",
        menu: "Data",
        params: r#"{"csv": string (header row first), "dataset"?: string (name it for a subreport instead of the report's own data)}"#,
        access: Access::Edit,
        run: data_load_csv,
    },
    CommandSpec { id: "data.connections", label: "Connections", menu: "Data", params: "{}", access: Access::Read, run: data_connections },
    CommandSpec {
        id: "data.saveConnection",
        label: "Save connection",
        menu: "Data",
        params: r#"{"name": string (letters, digits, _ - .), "kind": "sqlite" | "postgres" | "sqlserver", "path"?: string (sqlite), "host"?: string, "port"?: integer (default 5432, 1433 for sqlserver), "user"?: string, "database"?: string, "sslmode"?: "disable" | "prefer" | "require" | "verify-full" (postgres and sqlserver), "password"?: string (kept in the system keychain, never in files; "" removes it; absent keeps it), "description"?: string, "pictures"?: string (a folder on this computer where image fields' relative paths are read, such as an Odoo filestore `…/filestore/DATABASE`), "confirm"?: boolean (save; without it nothing changes and the result says what would be saved)}"#,
        access: Access::External,
        run: data_save_connection,
    },
    CommandSpec {
        id: "data.deleteConnection",
        label: "Delete connection",
        menu: "Data",
        params: r#"{"name": string, "confirm"?: boolean (delete it and its password; without it nothing changes)}"#,
        access: Access::External,
        run: data_delete_connection,
    },
    CommandSpec {
        id: "data.testConnection",
        label: "Test connection",
        menu: "Data",
        params: r#"{"name": string}"#,
        access: Access::Read,
        run: data_test_connection,
    },
    CommandSpec {
        id: "data.loadSqlite",
        label: "Load SQLite data",
        menu: "Data",
        params: r#"{"path": string (database file, opened read-only) or "saved": string (a saved connection), "query": string (one SELECT; report parameters as :name, :range.from, :range.to, IN (:list)), "params"?: {name: value or [values]}, "limit"?: integer, "timeoutSeconds"?: integer (default 30, at most 3600), "maxMegabytes"?: integer (memory the rows may take, default 1024, at most 16384), "cacheSeconds"?: integer (reuse the same query's rows read less than this long ago, at most 86400), "dataset"?: string (name it for a subreport instead of the report's own data)}"#,
        access: Access::Edit,
        run: data_load_sqlite,
    },
    CommandSpec {
        id: "data.describeSqlite",
        label: "Describe SQLite database",
        menu: "Data",
        params: r#"{"path": string (database file, opened read-only) or "saved": string (a saved connection), "table"?: string (only this table or view)}"#,
        access: Access::Read,
        run: data_describe_sqlite,
    },
    CommandSpec {
        id: "data.previewSqlite",
        label: "Preview SQLite table",
        menu: "Data",
        params: r#"{"path": string or "saved": string (a saved connection), "table": string (table or view), "limit"?: integer (default 20, at most 1000)}"#,
        access: Access::Read,
        run: data_preview_sqlite,
    },
    CommandSpec {
        id: "data.loadPostgres",
        label: "Load PostgreSQL data",
        menu: "Data",
        params: r#"{"connection": string (libpq connection string or postgresql:// URL; the password may come from PGPASSWORD) or "saved": string (a saved connection, password from the keychain), "query": string (one SELECT; report parameters as :name, :range.from, :range.to, IN (:list)), "params"?: {name: value or [values]}, "limit"?: integer, "timeoutSeconds"?: integer (default 30, at most 3600), "maxMegabytes"?: integer (memory the rows may take, default 1024, at most 16384), "cacheSeconds"?: integer (reuse the same query's rows read less than this long ago, at most 86400), "dataset"?: string (name it for a subreport instead of the report's own data)}"#,
        access: Access::Edit,
        run: data_load_postgres,
    },
    CommandSpec {
        id: "data.describePostgres",
        label: "Describe PostgreSQL database",
        menu: "Data",
        params: r#"{"connection": string (libpq string or postgresql:// URL) or "saved": string (a saved connection, password from the keychain), "table"?: string (only this table or view; `schema.table` outside public)}"#,
        access: Access::Read,
        run: data_describe_postgres,
    },
    CommandSpec {
        id: "data.previewPostgres",
        label: "Preview PostgreSQL table",
        menu: "Data",
        params: r#"{"connection": string (libpq string or postgresql:// URL) or "saved": string (a saved connection, password from the keychain), "table": string, "limit"?: integer (default 20, at most 1000)}"#,
        access: Access::Read,
        run: data_preview_postgres,
    },
    CommandSpec {
        id: "data.loadSqlServer",
        label: "Load SQL Server data",
        menu: "Data",
        params: r#"{"connection": string (ADO.NET connection string: Server=tcp:host,1433;User Id=…;Database=…; the password may come from SQLCMDPASSWORD) or "saved": string (a saved connection, password from the keychain), "query": string (one SELECT or WITH; report parameters as :name, :range.from, :range.to, IN (:list)), "params"?: {name: value or [values]}, "limit"?: integer, "timeoutSeconds"?: integer (default 30, at most 3600), "maxMegabytes"?: integer (memory the rows may take, default 1024, at most 16384), "cacheSeconds"?: integer (reuse the same query's rows read less than this long ago, at most 86400), "dataset"?: string (name it for a subreport instead of the report's own data)}"#,
        access: Access::Edit,
        run: data_load_sqlserver,
    },
    CommandSpec {
        id: "data.describeSqlServer",
        label: "Describe SQL Server database",
        menu: "Data",
        params: r#"{"connection": string (ADO.NET connection string) or "saved": string (a saved connection, password from the keychain), "table"?: string (only this table or view; `schema.table` outside dbo)}"#,
        access: Access::Read,
        run: data_describe_sqlserver,
    },
    CommandSpec {
        id: "data.previewSqlServer",
        label: "Preview SQL Server table",
        menu: "Data",
        params: r#"{"connection": string (ADO.NET connection string) or "saved": string (a saved connection, password from the keychain), "table": string, "limit"?: integer (default 20, at most 1000)}"#,
        access: Access::Read,
        run: data_preview_sqlserver,
    },
    CommandSpec {
        id: "data.loadReportData",
        label: "Load the report's data",
        menu: "Data",
        params: r#"{"connection"?: string (a saved connection to use instead of the report's), "params"?: {name: value or [values]}, "limit"?: integer, "timeoutSeconds"?: integer, "maxMegabytes"?: integer, "cacheSeconds"?: integer} (runs the report's `data` query, then its dataset queries, through the saved connection it names)"#,
        access: Access::Edit,
        run: data_load_report_data,
    },
    CommandSpec { id: "data.datasets", label: "Datasets", menu: "Data", params: "{}", access: Access::Read, run: data_datasets },
    CommandSpec {
        id: "data.preview",
        label: "Preview data",
        menu: "Data",
        params: r#"{"limit"?: integer (default 20, at most 1000), "dataset"?: string (a subreport's dataset instead of the report's rows)}"#,
        access: Access::Read,
        run: data_preview,
    },
    CommandSpec {
        id: "data.queryLog",
        label: "Query log",
        menu: "Data",
        params: r#"{"limit"?: integer (newest entries, default 50, at most 200)}"#,
        access: Access::Read,
        run: data_query_log,
    },
    CommandSpec { id: "data.clearQueryLog", label: "Clear query log", menu: "Data", params: "{}", access: Access::Edit, run: data_clear_query_log },
    CommandSpec { id: "data.clearCache", label: "Clear query cache", menu: "Data", params: "{}", access: Access::Edit, run: data_clear_cache },
    CommandSpec {
        id: "data.setPictureFolder",
        label: "Picture folder",
        menu: "Data",
        params: r#"{"path"?: string (a folder where image fields' relative paths are read, such as an Odoo filestore `…/filestore/DATABASE`; absent or "" clears it, and the saved connection's folder applies again)} (answers the folder in use)"#,
        access: Access::Edit,
        run: data_set_picture_folder,
    },
    CommandSpec { id: "report.parameters", label: "Report parameters", menu: "Report", params: "{}", access: Access::Read, run: report_parameters },
    CommandSpec {
        id: "view.setFilter",
        label: "Filter",
        menu: "View",
        params: r#"{"field": string (a column of the data), "values"?: [string] (rows whose field reads one of these, as the field's text), "from"?: string, "to"?: string (rows whose field lies between these, both kept: numbers, or dates by the day; either may be left out) — without values nor bounds, the field's filter is removed}"#,
        access: Access::Edit,
        run: view_set_filter,
    },
    CommandSpec { id: "view.clearFilters", label: "Clear filters", menu: "View", params: "{}", access: Access::Edit, run: view_clear_filters },
    CommandSpec { id: "view.filters", label: "Filters", menu: "View", params: "{}", access: Access::Read, run: view_filters },
    CommandSpec {
        id: "view.saveBookmark",
        label: "Save filters as bookmark",
        menu: "View",
        params: r#"{"name": string (a bookmark of that name is replaced)} (saves the viewer's filters in the report under that name; without filters, a bookmark that shows every row)"#,
        access: Access::Edit,
        run: view_save_bookmark,
    },
    CommandSpec {
        id: "view.applyBookmark",
        label: "Apply bookmark",
        menu: "View",
        params: r#"{"name": string (a bookmark of the report)} (its filters replace the viewer's)"#,
        access: Access::Edit,
        run: view_apply_bookmark,
    },
    CommandSpec {
        id: "view.removeBookmark",
        label: "Remove bookmark",
        menu: "View",
        params: r#"{"name": string (a bookmark of the report)}"#,
        access: Access::Edit,
        run: view_remove_bookmark,
    },
    CommandSpec { id: "view.bookmarks", label: "Bookmarks", menu: "View", params: "{}", access: Access::Read, run: view_bookmarks },
    CommandSpec { id: "edit.undo", label: "Undo", menu: "Edit", params: "{}", access: Access::Edit, run: edit_undo },
    CommandSpec { id: "edit.redo", label: "Redo", menu: "Edit", params: "{}", access: Access::Edit, run: edit_redo },
    CommandSpec {
        id: "report.setProperties",
        label: "Report properties",
        menu: "Report",
        params: r#"{"title"?: string, "locale"?: string (en, en-US, fr, de-CH…), "page"?: {"paper"?: "A4" | "A3" | "A5" | "Letter" | "Legal", "orientation"?: "portrait" | "landscape", "margin_mm"?: number, "columns"?: integer, "column_gap_mm"?: number, "width_mm"?: number, "height_mm"?: number, "fit_to_content"?: boolean (one page fitted to its content, as wide as its elements and as tall as its bands, for dashboards)}}"#,
        access: Access::Edit,
        run: report_set_properties,
    },
    CommandSpec {
        id: "report.setStructure",
        label: "Groups, sort, formulas and parameters",
        menu: "Report",
        params: r#"{"groups"?: [{"field", "keep_together"?, "repeat_header"?, "page_break_before"?, "restart_page_numbers"?, "min_rows"?: integer (rows kept together where a group starts and ends), "header"?, "footer"?}], "sort"?: [{"field", "descending"?}], "formulas"?: [{"name", "expression"}], "parameters"?: [{"name", "label"?, "type"?, "default"?, "choices"?, "multiple"?, "required"?}]} (each given list replaces the report's; a group keeps the bands you give it)"#,
        access: Access::Edit,
        run: report_set_structure,
    },
    CommandSpec {
        id: "report.setData",
        label: "Report data",
        menu: "Report",
        params: r#"{"connection": string (a saved connection's name; its address and password stay on each computer), "query": string, "datasets"?: [{"name": string, "query": string}] (subreport datasets, same connection)} or {"clear": true} (the data is then given when the report runs)"#,
        access: Access::Edit,
        run: report_set_data,
    },
    CommandSpec {
        id: "report.setBand",
        label: "Band properties",
        menu: "Report",
        params: r#"{"band": string (report_header, page_header, groups[N].header, detail, groups[N].footer, page_footer, report_footer), "height_mm"?: number, "visible_if"?: string or null, "page_break_before_if"?: string or null, "page_break_after_if"?: string or null, "rows_per_page"?: integer or null (detail band), "keep_with_next"?: boolean, "can_shrink"?: boolean, "hide_on_first_page"?: boolean (page header or footer), "hide_when_blank"?: boolean (hidden when every field, formula or total in it is blank), "fill_rows"?: boolean (detail band with rows_per_page: blank rows, lines and boxes only, fill the page after each outermost group)}"#,
        access: Access::Edit,
        run: report_set_band,
    },
    CommandSpec {
        id: "report.addElement",
        label: "Add element",
        menu: "Insert",
        params: r#"{"band": string, "element": {"x_mm", "y_mm", "width_mm", "height_mm": number, "content": {"kind": "text" | "field" | "formula" | "aggregate" | "parameter" | "line" | "rect" | "barcode" | "image" (with "data": base64 PNG, JPEG, WebP or GIF, or "field"; "fit"?: "contain" | "stretch") | …}, "style"?: {…}, "format"?: {…}}} (answers its index)"#,
        access: Access::Edit,
        run: report_add_element,
    },
    CommandSpec {
        id: "report.addElements",
        label: "Add elements",
        menu: "Insert",
        params: r#"{"elements": [{"band": string, "element": {…}}] (several elements added at once, in this order, one undo step: a group pasted or duplicated; at most 4096), "grow_bands"?: boolean (a band too low for the elements it gets is made high enough)} (answers each one's band and index)"#,
        access: Access::Edit,
        run: report_add_elements,
    },
    CommandSpec {
        id: "report.setElement",
        label: "Element properties",
        menu: "Report",
        params: r#"{"band": string, "index": integer, "element": {…} (replaces it), "move_to"?: string (another band; it goes last there)}"#,
        access: Access::Edit,
        run: report_set_element,
    },
    CommandSpec {
        id: "report.setElements",
        label: "Edit elements",
        menu: "Report",
        params: r#"{"elements": [{"band": string, "index": integer, "element": {…} (replaces it)}] (several elements changed at once, one undo step: a group moved, aligned or spaced; at most 4096)}"#,
        access: Access::Edit,
        run: report_set_elements,
    },
    CommandSpec {
        id: "report.removeElements",
        label: "Delete elements",
        menu: "Edit",
        params: r#"{"elements": [{"band": string, "index": integer}] (indexes as they are before any is removed; at most 4096)}"#,
        access: Access::Edit,
        run: report_remove_elements,
    },
    CommandSpec {
        id: "report.alignElements",
        label: "Align elements",
        menu: "Edit",
        params: r#"{"elements": [{"band": string, "index": integer}] (at least two), "edge": "left" | "center" | "right" | "top" | "middle" | "bottom"} (each element's edge, or centre, lined up with the selection's outermost one, or the middle of its extent; top, middle and bottom are measured in each element's own band; one undo step; answers how many moved)"#,
        access: Access::Edit,
        run: report_align_elements,
    },
    CommandSpec {
        id: "report.distributeElements",
        label: "Space elements evenly",
        menu: "Edit",
        params: r#"{"elements": [{"band": string, "index": integer}] (at least three), "axis": "horizontal" | "vertical"} (the selection keeps its outer edges; its elements, in the order of their centres, get equal gaps between them; vertical is measured in each element's own band; one undo step; answers how many moved)"#,
        access: Access::Edit,
        run: report_distribute_elements,
    },
    CommandSpec {
        id: "report.removeElement",
        label: "Delete element",
        menu: "Edit",
        params: r#"{"band": string, "index": integer}"#,
        access: Access::Edit,
        run: report_remove_element,
    },
    CommandSpec {
        id: "report.validate",
        label: "Check report",
        menu: "Report",
        params: r#"{"json"?: string (a definition to check instead of the open report)}"#,
        access: Access::Read,
        run: report_validate,
    },
    CommandSpec {
        id: "report.evaluateFormula",
        label: "Evaluate formula",
        menu: "Report",
        params: r#"{"expression": string (Excel-style: "[price] * [qty]", "IF([qty] > 10, \"bulk\", \"unit\")", "[amount] / SUM([amount])"), "limit"?: integer (rows, default 10, at most 1000), "params"?: {name: value or [values]}}"#,
        access: Access::Read,
        run: report_evaluate_formula,
    },
    CommandSpec {
        id: "report.render",
        label: "Render",
        menu: "Report",
        params: r#"{"format"?: "html" | "pdf" | "xlsx" | "docx" | "csv" | "json" (default "html"; pdf, xlsx and docx come back base64-encoded as pdfBase64, xlsxBase64, docxBase64; xlsx is one continuous sheet with numbers and dates typed, docx keeps the pages; "dataOnly": true with xlsx writes only the detail rows, as an Excel table with a header row: the group fields, then each value the detail band shows, headed by the text above it in the page or group header; "csv" (with "dataOnly": true) writes the same rows as CSV text in `csv`, numbers, booleans and dates raw, "separator"?: "," | ";" | "tab" | "|" (default ","); fonts from REPORTCRAFT_FONT/REPORTCRAFT_FONT_BOLD, CRAFT_FONTS_DIR or the system), "pages"?: string (some pages only, as printing takes them: "1-3,5", "8-"; not with xlsx), "skipLabels"?: integer (label positions already used on the first sheet: a partly used sheet of labels), "interactive"?: boolean (html only, not with "pages": a page whose clicks filter the report as the preview's do, one value at a time, with the report's bookmarks as buttons; every view a click can show is laid out ahead and written in, at most 100 views and 1,000 pages, the count in `views`), "params"?: {name: value or [values] (dates YYYY-MM-DD, ranges YYYY-MM-DD..YYYY-MM-DD)}, "timeoutSeconds"?: integer (default 120, at most 3600)}"#,
        access: Access::Read,
        run: report_render,
    },
];

pub fn commands() -> &'static [CommandSpec] {
    COMMANDS
}

pub fn find_command(id: &str) -> Option<&'static CommandSpec> {
    COMMANDS.iter().find(|c| c.id == id)
}

fn bad(command: &str, message: impl Into<String>) -> EngineError {
    EngineError::BadParams { command: command.to_owned(), message: message.into() }
}

fn str_param<'a>(command: &str, params: &'a Json, name: &str) -> EngineResult<&'a str> {
    params.get(name).and_then(Json::as_str).ok_or_else(|| bad(command, format!("`{name}` (string) is required")))
}

fn file_new(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let title = params.get("title").and_then(Json::as_str).unwrap_or("Untitled report");
    s.report = Report::new(title);
    s.filters.clear();
    s.rows = Default::default();
    s.refreshed_at = None;
    s.datasets.clear();
    Ok(json!({"title": title}))
}

fn file_open_sample(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let name = params.get("name").and_then(Json::as_str).unwrap_or("rentals");
    let (report, csv) = sample::by_name(name).ok_or_else(|| bad("file.openSample", format!("no sample named `{name}`")))?;
    set_rows(s, CsvSource::new(csv).read(None)?);
    s.report = report;
    s.filters.clear();
    Ok(json!({"title": s.report.title, "rows": s.rows.rows.len()}))
}

fn report_load(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let report = Report::from_json(str_param("report.load", params, "json")?)?;
    let title = report.title.clone();
    s.report = report;
    s.filters.clear();
    Ok(json!({"title": title}))
}

/// Converts an Odoo QWeb template into the session's report and loads sample rows shaped like
/// the data it reads, so it previews at once; what wasn't converted comes back as diagnostics.
fn file_import_qweb(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let xml = str_param("file.importQweb", params, "xml")?;
    let template = params.get("template").and_then(Json::as_str);
    let mut import = reportcraft_qweb::import(xml, template)?;
    let data = match params.get("connection").and_then(Json::as_str) {
        Some(connection) => Some(odoo_queries(s, connection, &mut import, params)?),
        None => None,
    };
    let columns = import.sample.columns.clone();
    set_rows(s, import.sample);
    s.datasets.clear();
    let mut datasets = Vec::new();
    for (name, rows) in import.datasets {
        datasets.push(json!({"name": name, "columns": rows.columns, "rows": rows.rows.len()}));
        s.datasets.insert(name, std::sync::Arc::new(rows));
    }
    s.report = import.report;
    s.filters.clear();
    Ok(json!({
        "title": s.report.title,
        "templates": import.templates,
        "columns": columns,
        "rows": s.rows.rows.len(),
        "datasets": datasets,
        "data": data,
        "diagnostics": import.diagnostics,
    }))
}

/// Gives an imported template the queries that read its columns from the Odoo database behind a
/// saved PostgreSQL connection: the fields' description is read model by model
/// (`ir_model_fields`, read-only), the queries are proposed (`reportcraft_qweb::odoo`) and set as
/// the report's data, filtered by a required `ids` parameter (the records to print). What they
/// can't read comes back with the import's diagnostics.
#[cfg(not(target_arch = "wasm32"))]
fn odoo_queries(s: &Session, connection: &str, import: &mut reportcraft_qweb::Import, params: &Json) -> EngineResult<Json> {
    use reportcraft_qweb::odoo;
    const CMD: &str = "file.importQweb";
    /// Rounds of reading fields: each follows the paths one join further.
    const MAX_ROUNDS: usize = 12;
    let kind = s.with_connections(|c| {
        c.get(connection)
            .map(|conn| conn.target.kind())
            .ok_or_else(|| reportcraft_core::Error::NotFound(format!("connection `{connection}` is not saved on this computer")))
    })?;
    if kind != "postgres" {
        return Err(bad(CMD, format!("connection `{connection}` is {kind}: Odoo queries need a PostgreSQL connection")));
    }
    let conninfo = postgres_conninfo(s, CMD, &json!({"saved": connection}))?;
    let text = |key: &str| params.get(key).and_then(Json::as_str).map(str::to_owned);
    let options = odoo::QueryOptions { model: text("model"), lines: text("lines"), lang: text("lang").unwrap_or_else(|| "en_US".into()) };
    let mut schema = odoo::OdooSchema::default();
    let (mut rounds, mut read) = (0, 0);
    let proposal = loop {
        let proposal = odoo::propose(&import.shape, &options, &schema)?;
        if proposal.missing.is_empty() {
            break proposal;
        }
        rounds += 1;
        read += proposal.missing.len();
        if rounds > MAX_ROUNDS || read > odoo::MAX_MODELS {
            return Err(bad(CMD, format!("the template's fields lead through more than {} models or {MAX_ROUNDS} joins", odoo::MAX_MODELS)));
        }
        let rows = reportcraft_postgres::PostgresSource::new(conninfo.clone(), odoo::metadata_query(&proposal.missing))
            .with_cancel(s.cancel().clone())
            .read(None)?;
        schema.add(&proposal.missing, &rows)?;
    };
    let binding = reportcraft_model::DataBinding {
        connection: connection.to_owned(),
        query: proposal.query.clone(),
        datasets: proposal
            .datasets
            .iter()
            .map(|(name, query)| reportcraft_model::DatasetQuery { name: name.clone(), query: query.clone() })
            .collect(),
    };
    binding.validate()?;
    import.report.data = Some(binding);
    if !import.report.parameters.iter().any(|p| p.name == odoo::IDS_PARAMETER) {
        import.report.parameters.push(reportcraft_model::Parameter {
            name: odoo::IDS_PARAMETER.into(),
            label: format!("Records to print ({} ids)", proposal.model),
            kind: reportcraft_model::ParamType::Integer,
            default: None,
            choices: Vec::new(),
            multiple: true,
            required: true,
        });
    }
    import.diagnostics.extend(proposal.diagnostics);
    let datasets: Vec<Json> = proposal.datasets.iter().map(|(name, query)| json!({"name": name, "query": query})).collect();
    Ok(json!({"connection": connection, "model": proposal.model, "query": proposal.query, "datasets": datasets}))
}

#[cfg(target_arch = "wasm32")]
fn odoo_queries(_: &Session, _: &str, _: &mut reportcraft_qweb::Import, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("saved connections are not available in the web build".into()).into())
}

fn report_get(s: &mut Session, _: &Json) -> EngineResult<Json> {
    serde_json::to_value(&s.report).map_err(|e| EngineError::Internal(e.to_string()))
}

fn data_load_csv(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let rows = CsvSource::new(str_param("data.loadCsv", params, "csv")?).read(None)?;
    if let Some(name) = dataset_of("data.loadCsv", params)? {
        if !s.datasets.contains_key(&name) && s.datasets.len() >= MAX_DATASETS {
            return Err(bad("data.loadCsv", format!("at most {MAX_DATASETS} datasets")));
        }
        let n = rows.rows.len();
        let columns = serde_json::to_value(&rows.columns).unwrap_or_default();
        s.datasets.insert(name.clone(), std::sync::Arc::new(rows));
        return Ok(json!({"dataset": name, "columns": columns, "rows": n}));
    }
    set_rows(s, rows);
    Ok(json!({"columns": s.rows.columns, "rows": s.rows.rows.len()}))
}

/// Most named datasets a session keeps.
const MAX_DATASETS: usize = 64;

/// The `dataset` a load names, checked: letters, digits, `_` or `-`.
fn dataset_of(command: &str, params: &Json) -> EngineResult<Option<String>> {
    match params.get("dataset") {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(name)) if !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') => {
            Ok(Some(name.clone()))
        }
        Some(_) => Err(bad(command, "`dataset` must be a name of letters, digits, `_` or `-` (at most 64)")),
    }
}

fn data_datasets(s: &mut Session, _: &Json) -> EngineResult<Json> {
    let list: Vec<Json> = s.datasets.iter().map(|(name, rows)| json!({"name": name, "columns": rows.columns, "rows": rows.rows.len()})).collect();
    Ok(json!({"datasets": list}))
}

/// Hands newly read rows to the report, noting when they were read.
fn set_rows(s: &mut Session, rows: RowSet) {
    s.rows = std::sync::Arc::new(rows);
    s.refreshed_at = now_local();
    // Not from a saved connection: its picture folder no longer applies.
    s.connection_pictures = None;
}

/// The time now, RFC 3339 with the local offset; `None` in the web build (no clock).
#[cfg(not(target_arch = "wasm32"))]
fn now_local() -> Option<String> {
    Some(chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
}

#[cfg(target_arch = "wasm32")]
fn now_local() -> Option<String> {
    None
}

/// Whether an external action is confirmed (`"confirm": true`). A session whose policy keeps
/// external actions for a person refuses the confirmation instead of acting.
#[cfg(not(target_arch = "wasm32"))]
fn confirmed(s: &Session, command: &str, params: &Json) -> EngineResult<bool> {
    let asked = params.get("confirm").and_then(Json::as_bool).unwrap_or(false);
    if asked && !s.policy.external_actions {
        return Err(bad(
            command,
            "only a person can confirm this (from the app or the command line); without `confirm`, the result shows what would be done",
        ));
    }
    Ok(asked)
}

/// Refuses a raw file path or connection string when the session may use saved connections only.
#[cfg(not(target_arch = "wasm32"))]
fn raw_source_allowed(s: &Session, command: &str) -> EngineResult<()> {
    if s.policy.raw_sources {
        Ok(())
    } else {
        Err(bad(
            command,
            "this session may use saved connections only: pass `saved` with a name from data.connections, or ask the user to save the database (`reportcraft-cli connections save`)",
        ))
    }
}

/// The database file: `path`, or the file of the saved connection named by `saved`.
#[cfg(not(target_arch = "wasm32"))]
fn sqlite_path(s: &Session, command: &str, params: &Json) -> EngineResult<String> {
    match params.get("saved").and_then(Json::as_str) {
        Some(name) => Ok(s.with_connections(|c| c.sqlite_path(name))?),
        None => {
            raw_source_allowed(s, command)?;
            str_param(command, params, "path").map(str::to_owned).map_err(|_| bad(command, "`path` or `saved` (a saved connection) is required"))
        }
    }
}

/// The libpq connection: `connection`, or the saved connection named by `saved` (its password
/// from the keychain). Never shown: sources report `user@host:port/database`.
#[cfg(not(target_arch = "wasm32"))]
fn postgres_conninfo(s: &Session, command: &str, params: &Json) -> EngineResult<String> {
    match params.get("saved").and_then(Json::as_str) {
        Some(name) => Ok(s.with_connections(|c| c.conninfo(name))?),
        None => {
            raw_source_allowed(s, command)?;
            str_param(command, params, "connection")
                .map(str::to_owned)
                .map_err(|_| bad(command, "`connection` or `saved` (a saved connection) is required"))
        }
    }
}

/// The SQL Server connection: `connection` (ADO.NET), or the saved connection named by `saved`
/// with its password from the keychain. A source for schema and previews; never shown.
#[cfg(not(target_arch = "wasm32"))]
fn sqlserver_database(s: &Session, command: &str, params: &Json) -> EngineResult<reportcraft_sqlserver::SqlServerSource> {
    match params.get("saved").and_then(Json::as_str) {
        Some(name) => {
            let (ado, password) = s.with_connections(|c| c.sqlserver(name))?;
            Ok(reportcraft_sqlserver::SqlServerSource::database(ado).with_password(password))
        }
        None => {
            raw_source_allowed(s, command)?;
            let ado =
                str_param(command, params, "connection").map_err(|_| bad(command, "`connection` or `saved` (a saved connection) is required"))?;
            Ok(reportcraft_sqlserver::SqlServerSource::database(ado))
        }
    }
}

/// The database a saved connection of this kind points to, for its schema.
#[cfg(not(target_arch = "wasm32"))]
fn saved_database(s: &Session, command: &str, name: &str, kind: &str) -> EngineResult<Box<dyn reportcraft_data::SchemaSource>> {
    let saved = json!({"saved": name});
    Ok(match kind {
        "sqlite" => Box::new(reportcraft_sqlite::SqliteSource::database(&sqlite_path(s, command, &saved)?)),
        "sqlserver" => Box::new(sqlserver_database(s, command, &saved)?),
        _ => Box::new(reportcraft_postgres::PostgresSource::database(&postgres_conninfo(s, command, &saved)?)),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn data_connections(s: &mut Session, _: &Json) -> EngineResult<Json> {
    s.with_connections(|c| {
        let mut list = Vec::new();
        for conn in c.list() {
            list.push(json!({
                "name": conn.name,
                "kind": conn.target.kind(),
                "target": conn.target.describe(),
                "description": conn.description,
                "pictures": conn.pictures,
                "password": c.has_password(&conn.name).unwrap_or(false),
            }));
        }
        Ok(json!({"connections": list, "settings": c.settings_path().map(|p| p.display().to_string())}))
    })
    .map_err(Into::into)
}

/// A connection from the parameters (`name`, `kind` and the kind's fields).
#[cfg(not(target_arch = "wasm32"))]
fn connection_of(params: &Json) -> EngineResult<reportcraft_connections::Connection> {
    const CMD: &str = "data.saveConnection";
    let text = |k: &str| str_param(CMD, params, k).map(str::to_owned);
    let port = |default: u16| match params.get("port") {
        None | Some(Json::Null) => Ok(default),
        Some(p) => p.as_u64().and_then(|p| u16::try_from(p).ok()).ok_or_else(|| bad(CMD, "`port` must be a port number")),
    };
    let sslmode = || params.get("sslmode").and_then(Json::as_str).filter(|m| !m.is_empty()).map(str::to_owned);
    let target = match str_param(CMD, params, "kind")? {
        "sqlite" => reportcraft_connections::Target::Sqlite { path: text("path")? },
        "postgres" => reportcraft_connections::Target::Postgres {
            host: text("host")?,
            port: port(5432)?,
            user: text("user")?,
            database: text("database")?,
            sslmode: sslmode(),
        },
        "sqlserver" => reportcraft_connections::Target::SqlServer {
            host: text("host")?,
            port: port(1433)?,
            user: text("user")?,
            database: text("database")?,
            sslmode: sslmode(),
        },
        other => return Err(bad(CMD, format!("`kind` is sqlite, postgres or sqlserver, not `{other}`"))),
    };
    Ok(reportcraft_connections::Connection {
        name: text("name")?,
        target,
        description: params.get("description").and_then(Json::as_str).unwrap_or_default().to_owned(),
        pictures: params.get("pictures").and_then(Json::as_str).map(str::trim).filter(|p| !p.is_empty()).map(str::to_owned),
    })
}

/// Saves a connection (its password to the keychain) with `"confirm": true`; otherwise says what
/// would be saved.
#[cfg(not(target_arch = "wasm32"))]
fn data_save_connection(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let connection = connection_of(params)?;
    connection.check()?;
    let password = params.get("password").and_then(Json::as_str);
    let summary = json!({"name": connection.name, "kind": connection.target.kind(), "target": connection.target.describe()});
    if !confirmed(s, "data.saveConnection", params)? {
        return Ok(json!({"saved": false, "connection": summary, "password": password.map(|p| !p.is_empty())}));
    }
    s.with_connections(|c| c.save(connection, password))?;
    Ok(json!({"saved": true, "connection": summary, "password": password.map(|p| !p.is_empty())}))
}

#[cfg(not(target_arch = "wasm32"))]
fn data_delete_connection(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.deleteConnection";
    let name = str_param(CMD, params, "name")?.to_owned();
    if !confirmed(s, CMD, params)? {
        let exists = s.with_connections(|c| Ok(c.get(&name).is_some()))?;
        return Ok(json!({"deleted": false, "exists": exists}));
    }
    let deleted = s.with_connections(|c| c.delete(&name))?;
    Ok(json!({"deleted": deleted}))
}

/// Opens a saved connection and reads its schema: whether it works, and what it holds.
#[cfg(not(target_arch = "wasm32"))]
fn data_test_connection(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.testConnection";
    let name = str_param(CMD, params, "name")?;
    let kind = s.with_connections(|c| {
        c.get(name).map(|conn| conn.target.kind()).ok_or_else(|| reportcraft_core::Error::NotFound(format!("connection `{name}`")))
    })?;
    let schema = saved_database(s, CMD, name, kind)?.schema()?;
    Ok(json!({"ok": true, "kind": kind, "tables": schema.tables.len()}))
}

#[cfg(target_arch = "wasm32")]
fn data_connections(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Ok(json!({"connections": [], "settings": null}))
}

#[cfg(target_arch = "wasm32")]
fn data_save_connection(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("saved connections are not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_delete_connection(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("saved connections are not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_test_connection(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("saved connections are not available in the web build".into()).into())
}

#[cfg(not(target_arch = "wasm32"))]
fn data_load_sqlite(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.loadSqlite";
    let path = &sqlite_path(s, CMD, params)?;
    let query = str_param(CMD, params, "query")?;
    let (limit, timeout) = limits_of(params);
    let bound = bound_query(s, CMD, query, params, reportcraft_data::Dialect::Sqlite)?;
    let source = reportcraft_sqlite::SqliteSource::new(path, bound.sql.clone())
        .with_binds(bound.values.clone())
        .with_timeout(timeout)
        .with_cancel(s.cancel().clone())
        .with_max_bytes(max_bytes_of(params));
    load_from_database(s, Query { command: CMD, source: "sqlite", target: path.to_owned(), bound: &bound, limit }, params, || source.read(limit))
}

/// A database query about to run, as the log and the cache know it.
#[cfg(not(target_arch = "wasm32"))]
struct Query<'a> {
    command: &'a str,
    source: &'a str,
    target: String,
    bound: &'a reportcraft_data::Bound,
    limit: Option<usize>,
}

/// Runs `read` (or takes its rows from the cache when `cacheSeconds` allows), logs it and hands
/// the rows to the report.
#[cfg(not(target_arch = "wasm32"))]
fn load_from_database(s: &mut Session, q: Query<'_>, params: &Json, read: impl FnOnce() -> reportcraft_core::Result<RowSet>) -> EngineResult<Json> {
    let dataset = dataset_of(q.command, params)?;
    if let Some(name) = &dataset
        && !s.datasets.contains_key(name)
        && s.datasets.len() >= MAX_DATASETS
    {
        return Err(bad(q.command, format!("at most {MAX_DATASETS} datasets")));
    }
    let max_age = params.get("cacheSeconds").and_then(Json::as_u64).unwrap_or(0).min(86_400);
    let key = format!("{}\n{}\n{}\n{:?}\n{:?}\n{}", q.source, q.target, q.bound.sql, q.bound.values, q.limit, max_bytes_of(params));
    let mut logged = Logged::new(q.command, q.source, q.target, q.bound);
    if max_age > 0
        && let Some(hit) = s.cache.get(&key, std::time::Duration::from_secs(max_age))
    {
        logged.entry.from_cache = true;
        logged.entry.rows = Some(hit.rows.rows.len());
        s.query_log.push(logged.entry);
        return Ok(hand_over(s, dataset, hit.rows, Some(hit.refreshed_at), true, saved_pictures(s, params)));
    }
    let rows = std::sync::Arc::new(logged.finish(&mut s.query_log, read())?);
    let at = now_local();
    if max_age > 0 {
        s.cache.put(key, std::sync::Arc::clone(&rows), at.clone().unwrap_or_default());
    }
    Ok(hand_over(s, dataset, rows, at, false, saved_pictures(s, params)))
}

/// The picture folder of the saved connection `params` names (`saved`), when it has one.
#[cfg(not(target_arch = "wasm32"))]
fn saved_pictures(s: &Session, params: &Json) -> Option<std::path::PathBuf> {
    let name = params.get("saved").and_then(Json::as_str)?;
    s.with_connections(|c| Ok(c.get(name).and_then(|conn| conn.pictures.clone()))).ok().flatten().map(std::path::PathBuf::from)
}

/// Gives loaded rows to the report, or to a named dataset, and says what was loaded.
#[cfg(not(target_arch = "wasm32"))]
fn hand_over(
    s: &mut Session,
    dataset: Option<String>,
    rows: std::sync::Arc<RowSet>,
    at: Option<String>,
    from_cache: bool,
    pictures: Option<std::path::PathBuf>,
) -> Json {
    let mut out = json!({"columns": rows.columns, "rows": rows.rows.len(), "refreshedAt": at, "fromCache": from_cache});
    match dataset {
        Some(name) => {
            if let Some(map) = out.as_object_mut() {
                map.insert("dataset".into(), Json::String(name.clone()));
            }
            s.datasets.insert(name, rows);
        }
        None => {
            s.rows = rows;
            s.refreshed_at = at;
            s.connection_pictures = pictures;
        }
    }
    out
}

#[cfg(not(target_arch = "wasm32"))]
fn data_describe_sqlite(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let path = sqlite_path(s, "data.describeSqlite", params)?;
    describe(&reportcraft_sqlite::SqliteSource::database(&path), params)
}

#[cfg(not(target_arch = "wasm32"))]
fn data_preview_sqlite(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.previewSqlite";
    let path = sqlite_path(s, CMD, params)?;
    preview(&reportcraft_sqlite::SqliteSource::database(&path), CMD, params)
}

/// The schema, or one table of it, as JSON.
#[cfg(not(target_arch = "wasm32"))]
fn describe(source: &dyn reportcraft_data::SchemaSource, params: &Json) -> EngineResult<Json> {
    let schema = source.schema()?;
    let value = match params.get("table").and_then(Json::as_str) {
        Some(name) => {
            let table = schema.table(name).ok_or_else(|| reportcraft_core::Error::NotFound(format!("table or view `{name}`")))?;
            serde_json::to_value(table)
        }
        None => serde_json::to_value(&schema),
    };
    value.map_err(|e| EngineError::Internal(e.to_string()))
}

/// The first rows of one table as JSON.
#[cfg(not(target_arch = "wasm32"))]
fn preview(source: &dyn reportcraft_data::SchemaSource, command: &str, params: &Json) -> EngineResult<Json> {
    let table = str_param(command, params, "table")?;
    let limit = params.get("limit").and_then(Json::as_u64).unwrap_or(20).min(1_000);
    let rows = source.preview(table, usize::try_from(limit).unwrap_or(1_000))?;
    Ok(json!({"columns": rows.columns, "rows": rows.rows}))
}

/// The query with the report's parameters bound. Parameters are resolved only when the query
/// uses them, so a report with a required parameter can still load data that doesn't need it.
#[cfg(not(target_arch = "wasm32"))]
fn bound_query(s: &Session, command: &str, query: &str, params: &Json, dialect: reportcraft_data::Dialect) -> EngineResult<reportcraft_data::Bound> {
    let declared: Vec<&str> = s.report.parameters.iter().map(|p| p.name.as_str()).collect();
    let probe = reportcraft_data::bind(query, &std::collections::BTreeMap::new(), &declared, dialect)?;
    if probe.values.is_empty() {
        return Ok(probe);
    }
    let resolved = resolve_parameters(s, command, params)?;
    Ok(reportcraft_data::bind(query, &resolved, &declared, dialect)?)
}

/// A query being run, recorded in the log when it ends.
#[cfg(not(target_arch = "wasm32"))]
struct Logged {
    entry: crate::QueryLogEntry,
    started: std::time::Instant,
}

#[cfg(not(target_arch = "wasm32"))]
impl Logged {
    fn new(command: &str, source: &str, target: String, bound: &reportcraft_data::Bound) -> Self {
        let entry = crate::QueryLogEntry {
            at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            command: command.to_owned(),
            source: source.to_owned(),
            target,
            sql: bound.sql.clone(),
            values: bound.values.iter().map(reportcraft_data::BindValue::as_text).collect(),
            duration_ms: 0,
            rows: None,
            error: None,
            from_cache: false,
        };
        // Native only (this type doesn't exist in the web build, which has no clock).
        #[allow(clippy::disallowed_methods)]
        let started = std::time::Instant::now();
        Self { entry, started }
    }

    fn finish(mut self, log: &mut crate::QueryLog, result: reportcraft_core::Result<RowSet>) -> reportcraft_core::Result<RowSet> {
        self.entry.duration_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
        match &result {
            Ok(rows) => self.entry.rows = Some(rows.rows.len()),
            Err(e) => self.entry.error = Some(e.to_string()),
        }
        log.push(self.entry);
        result
    }
}

/// The memory the loaded rows may take (`maxMegabytes`).
#[cfg(not(target_arch = "wasm32"))]
fn max_bytes_of(params: &Json) -> usize {
    params
        .get("maxMegabytes")
        .and_then(Json::as_u64)
        .and_then(|mb| usize::try_from(mb).ok())
        .map_or(reportcraft_core::limits::DEFAULT_DATA_BYTES, |mb| mb.max(1).saturating_mul(1 << 20))
}

/// Optional row limit and time limit shared by the database loaders.
#[cfg(not(target_arch = "wasm32"))]
fn limits_of(params: &Json) -> (Option<usize>, std::time::Duration) {
    let limit = params.get("limit").and_then(Json::as_u64).map(|n| usize::try_from(n).unwrap_or(usize::MAX));
    let timeout = params.get("timeoutSeconds").and_then(Json::as_u64).unwrap_or(30).clamp(1, 3_600);
    (limit, std::time::Duration::from_secs(timeout))
}

#[cfg(not(target_arch = "wasm32"))]
fn data_load_postgres(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.loadPostgres";
    let connection = &postgres_conninfo(s, CMD, params)?;
    let query = str_param(CMD, params, "query")?;
    let (limit, timeout) = limits_of(params);
    let bound = bound_query(s, CMD, query, params, reportcraft_data::Dialect::Postgres)?;
    let source = reportcraft_postgres::PostgresSource::new(connection, bound.sql.clone())
        .with_binds(bound.values.clone())
        .with_timeout(timeout)
        .with_cancel(s.cancel().clone())
        .with_max_bytes(max_bytes_of(params));
    let target = source.target();
    load_from_database(s, Query { command: CMD, source: "postgres", target, bound: &bound, limit }, params, || source.read(limit))
}

#[cfg(not(target_arch = "wasm32"))]
fn data_describe_postgres(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let connection = postgres_conninfo(s, "data.describePostgres", params)?;
    describe(&reportcraft_postgres::PostgresSource::database(&connection), params)
}

#[cfg(not(target_arch = "wasm32"))]
fn data_preview_postgres(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.previewPostgres";
    let connection = postgres_conninfo(s, CMD, params)?;
    preview(&reportcraft_postgres::PostgresSource::database(&connection), CMD, params)
}

#[cfg(not(target_arch = "wasm32"))]
fn data_load_sqlserver(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.loadSqlServer";
    let database = sqlserver_database(s, CMD, params)?;
    let query = str_param(CMD, params, "query")?;
    let (limit, timeout) = limits_of(params);
    let bound = bound_query(s, CMD, query, params, reportcraft_data::Dialect::SqlServer)?;
    let source = database
        .with_query(bound.sql.clone())
        .with_binds(bound.values.clone())
        .with_timeout(timeout)
        .with_cancel(s.cancel().clone())
        .with_max_bytes(max_bytes_of(params));
    let target = source.target();
    load_from_database(s, Query { command: CMD, source: "sqlserver", target, bound: &bound, limit }, params, || source.read(limit))
}

#[cfg(not(target_arch = "wasm32"))]
fn data_describe_sqlserver(s: &mut Session, params: &Json) -> EngineResult<Json> {
    describe(&sqlserver_database(s, "data.describeSqlServer", params)?, params)
}

#[cfg(not(target_arch = "wasm32"))]
fn data_preview_sqlserver(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.previewSqlServer";
    preview(&sqlserver_database(s, CMD, params)?, CMD, params)
}

/// The load command of a kind of saved connection.
#[cfg(not(target_arch = "wasm32"))]
fn loader(kind: &str) -> fn(&mut Session, &Json) -> EngineResult<Json> {
    match kind {
        "sqlite" => data_load_sqlite,
        "sqlserver" => data_load_sqlserver,
        _ => data_load_postgres,
    }
}

/// Runs the report's own query and dataset queries through the saved connection it names. All or
/// nothing: if one query fails, the rows and datasets stay as they were.
#[cfg(not(target_arch = "wasm32"))]
fn data_load_report_data(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.loadReportData";
    let binding = s
        .report
        .data
        .clone()
        .ok_or_else(|| bad(CMD, "the report has no `data`: set it with report.setData, or load rows with data.loadCsv or a database command"))?;
    let name = params.get("connection").and_then(Json::as_str).unwrap_or(&binding.connection).to_owned();
    let kind = s.with_connections(|c| {
        c.get(&name).map(|conn| conn.target.kind()).ok_or_else(|| {
            reportcraft_core::Error::NotFound(format!(
                "connection `{name}` is not saved on this computer: save it under that name (Data ▸ Connections, or `reportcraft-cli connections save {name} …`)"
            ))
        })
    })?;
    let load = loader(kind);
    let mut p = params.as_object().cloned().unwrap_or_default();
    p.remove("connection");
    p.remove("dataset");
    p.insert("saved".into(), Json::String(name.clone()));
    p.insert("query".into(), Json::String(binding.query.clone()));
    let before = (std::sync::Arc::clone(&s.rows), s.refreshed_at.clone(), s.datasets.clone());
    let restore = |s: &mut Session, e: EngineError| {
        (s.rows, s.refreshed_at, s.datasets) = before.clone();
        e
    };
    let main = load(s, &Json::Object(p.clone())).map_err(|e| restore(s, e))?;
    let mut datasets = Vec::new();
    for d in &binding.datasets {
        p.insert("query".into(), Json::String(d.query.clone()));
        p.insert("dataset".into(), Json::String(d.name.clone()));
        let r = load(s, &Json::Object(p.clone())).map_err(|e| restore(s, e))?;
        datasets.push(json!({"dataset": d.name, "rows": r["rows"]}));
    }
    Ok(json!({
        "connection": name,
        "kind": kind,
        "columns": main["columns"],
        "rows": main["rows"],
        "refreshedAt": main["refreshedAt"],
        "fromCache": main["fromCache"],
        "datasets": datasets,
    }))
}

#[cfg(target_arch = "wasm32")]
fn data_load_report_data(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("saved connections are not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_load_sqlserver(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("SQL Server is not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_describe_sqlserver(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("SQL Server is not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_preview_sqlserver(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("SQL Server is not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_load_postgres(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("PostgreSQL is not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_describe_postgres(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("PostgreSQL is not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_preview_postgres(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("PostgreSQL is not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_describe_sqlite(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("SQLite is not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_preview_sqlite(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("SQLite is not available in the web build".into()).into())
}

#[cfg(target_arch = "wasm32")]
fn data_load_sqlite(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("SQLite is not available in the web build".into()).into())
}

fn data_preview(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let limit = params.get("limit").and_then(Json::as_u64).unwrap_or(20).min(1_000);
    let limit = usize::try_from(limit).unwrap_or(1_000);
    let data = match dataset_of("data.preview", params)? {
        Some(name) => std::sync::Arc::clone(s.datasets.get(&name).ok_or_else(|| reportcraft_core::Error::NotFound(format!("dataset `{name}`")))?),
        None => std::sync::Arc::clone(&s.rows),
    };
    let rows: Vec<_> = data.rows.iter().take(limit).collect();
    Ok(json!({"columns": data.columns, "rows": rows, "total": data.rows.len()}))
}

fn data_query_log(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let limit = params.get("limit").and_then(Json::as_u64).unwrap_or(50);
    let limit = usize::try_from(limit).unwrap_or(usize::MAX).min(crate::query_log::MAX_ENTRIES);
    let entries: Vec<_> = s.query_log.last(limit).collect();
    Ok(json!({"entries": entries, "kept": s.query_log.len(), "dropped": s.query_log.dropped()}))
}

fn data_clear_cache(s: &mut Session, _: &Json) -> EngineResult<Json> {
    let cleared = s.cache.len();
    s.cache.clear();
    Ok(json!({"cleared": cleared}))
}

fn data_clear_query_log(s: &mut Session, _: &Json) -> EngineResult<Json> {
    let cleared = s.query_log.len();
    s.query_log.clear();
    Ok(json!({"cleared": cleared}))
}

fn report_validate(s: &mut Session, params: &Json) -> EngineResult<Json> {
    use reportcraft_model::{Diagnostic, Severity};
    let columns = (!s.rows.columns.is_empty()).then_some(s.rows.columns.as_slice());
    let datasets: std::collections::BTreeMap<String, Vec<reportcraft_core::Column>> =
        s.datasets.iter().map(|(name, rows)| (name.clone(), rows.columns.clone())).collect();
    let diagnostics = match params.get("json").and_then(Json::as_str) {
        Some(text) => match Report::from_json(text) {
            Ok(report) => report.check_with_datasets(columns, &datasets),
            Err(e) => vec![Diagnostic { severity: Severity::Error, location: "file".into(), message: e.to_string() }],
        },
        None => s.report.check_with_datasets(columns, &datasets),
    };
    let mut diagnostics = diagnostics;
    let checked = match params.get("json").and_then(Json::as_str) {
        Some(text) => Report::from_json(text).ok().and_then(|r| r.data),
        None => s.report.data.clone(),
    };
    if let Some(data) = checked
        && !connection_is_saved(s, &data.connection)
    {
        diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            location: "data.connection".into(),
            message: format!("connection `{}` is not saved on this computer: save it under that name to load the report's data", data.connection),
        });
    }
    let errors = diagnostics.iter().filter(|d| d.severity == Severity::Error).count();
    Ok(json!({
        "valid": errors == 0,
        "errors": errors,
        "warnings": diagnostics.len() - errors,
        "dataChecked": columns.is_some(),
        "diagnostics": diagnostics,
    }))
}

/// A formula's values over the first rows of the loaded data (named formulas computed, every
/// row summarised), to try a formula before placing it.
fn report_evaluate_formula(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.evaluateFormula";
    let expression = str_param(CMD, params, "expression")?;
    let limit = params.get("limit").and_then(Json::as_u64).unwrap_or(10).min(1_000);
    let resolved = resolve_parameters(s, CMD, params)?;
    let mut values: Params = resolved.iter().map(|(k, v)| (k.clone(), v.display())).collect();
    if let Some(now) = now_local() {
        values.insert(reportcraft_layout::PRINTED_AT.to_owned(), now);
    }
    let limit = usize::try_from(limit).unwrap_or(1_000);
    let results = reportcraft_layout::evaluate_formula(&s.report, (&s.rows, &s.datasets), &values, expression, limit)?;
    Ok(json!({"values": results, "rows": s.rows.rows.len()}))
}

/// Puts back the report as it was before the last change to it.
/// The viewer's filters, the rows of the data they keep, and the fields they name that neither
/// the data nor the report (a named formula, a subreport's result) has.
fn view_state(s: &Session) -> Json {
    let computed = |name: &str| {
        s.report.formulas.iter().any(|f| f.name.eq_ignore_ascii_case(name))
            || s.report.bands().into_iter().flat_map(|(_, b)| &b.elements).any(|el| {
                matches!(&el.content, reportcraft_model::Content::Subreport { results, .. } if results.iter().any(|r| r.name.eq_ignore_ascii_case(name)))
            })
    };
    let ignored: Vec<&str> =
        s.filters.iter().filter(|f| s.rows.column_index(&f.field).is_none() && !computed(&f.field)).map(|f| f.field.as_str()).collect();
    json!({"filters": s.filters, "rows": s.shown_rows().rows.len(), "of": s.rows.rows.len(), "ignored": ignored})
}

fn view_set_filter(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "view.setFilter";
    let field = str_param(CMD, params, "field")?.trim().to_owned();
    if field.is_empty() {
        return Err(bad(CMD, "`field` is empty"));
    }
    let values: Vec<String> = match params.get("values") {
        None | Some(Json::Null) => Vec::new(),
        Some(v) => v
            .as_array()
            .ok_or_else(|| bad(CMD, "`values` is an array of strings"))?
            .iter()
            .map(|v| v.as_str().map(str::to_owned).ok_or_else(|| bad(CMD, "`values` holds strings only")))
            .collect::<EngineResult<_>>()?,
    };
    if values.len() > crate::MAX_FILTER_VALUES {
        return Err(bad(CMD, format!("a filter keeps at most {} values", crate::MAX_FILTER_VALUES)));
    }
    let range = filter_range(params)?;
    let at = s.filters.iter().position(|f| f.field.eq_ignore_ascii_case(&field));
    match (at, values.is_empty() && range.is_none()) {
        (Some(i), true) => {
            s.filters.remove(i);
        }
        (Some(i), false) => {
            if let Some(f) = s.filters.get_mut(i) {
                f.values = values;
                f.range = range;
            }
        }
        (None, true) => {}
        (None, false) if s.filters.len() >= crate::MAX_FILTERS => return Err(bad(CMD, format!("at most {} filters", crate::MAX_FILTERS))),
        (None, false) => s.filters.push(crate::ViewFilter { field, values, range }),
    }
    Ok(view_state(s))
}

/// The bounds `view.setFilter` keeps the rows between, `None` without any: each a number or a
/// date.
fn filter_range(params: &Json) -> EngineResult<Option<reportcraft_layout::Range>> {
    const CMD: &str = "view.setFilter";
    let bound = |name: &str| -> EngineResult<Option<String>> {
        match params.get(name) {
            None | Some(Json::Null) => Ok(None),
            Some(Json::Number(n)) => Ok(Some(n.to_string())),
            Some(Json::String(t)) if t.trim().is_empty() => Ok(None),
            Some(Json::String(t)) if t.chars().count() <= 64 && reportcraft_layout::range_reads(t) => Ok(Some(t.trim().to_owned())),
            Some(_) => Err(bad(CMD, format!("`{name}` is a number or a date (2026-03-31)"))),
        }
    };
    let (from, to) = (bound("from")?, bound("to")?);
    Ok((from.is_some() || to.is_some()).then_some(reportcraft_layout::Range { from, to }))
}

fn view_clear_filters(s: &mut Session, _: &Json) -> EngineResult<Json> {
    s.filters.clear();
    Ok(view_state(s))
}

fn view_filters(s: &mut Session, _: &Json) -> EngineResult<Json> {
    Ok(view_state(s))
}

/// Where the report's bookmark named by `params`' `name` is (whatever the case).
fn bookmark_at(s: &Session, command: &str, params: &Json) -> EngineResult<usize> {
    let name = str_param(command, params, "name")?.trim();
    let bookmarks = &s.report.bookmarks;
    bookmarks.iter().position(|b| b.name.trim().eq_ignore_ascii_case(name)).ok_or_else(|| {
        let names: Vec<&str> = bookmarks.iter().map(|b| b.name.as_str()).collect();
        let known = if names.is_empty() { "the report has none".to_owned() } else { format!("bookmarks: {}", names.join(", ")) };
        bad(command, format!("no bookmark `{name}` ({known})"))
    })
}

fn view_save_bookmark(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "view.saveBookmark";
    let name = str_param(CMD, params, "name")?.trim().to_owned();
    if !reportcraft_model::bookmark_name_is_valid(&name) {
        return Err(bad(CMD, format!("a bookmark's name is 1 to {} characters, not blank", reportcraft_model::MAX_BOOKMARK_NAME)));
    }
    let bookmark = reportcraft_model::Bookmark { name, filters: s.filters.clone() };
    edit_report(s, CMD, |report| {
        match report.bookmarks.iter_mut().find(|b| b.name.trim().eq_ignore_ascii_case(&bookmark.name)) {
            Some(b) => *b = bookmark,
            None => report.bookmarks.push(bookmark),
        }
        Ok(json!({"bookmarks": report.bookmarks}))
    })
}

fn view_apply_bookmark(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let at = bookmark_at(s, "view.applyBookmark", params)?;
    s.filters = s.report.bookmarks.get(at).map(|b| b.filters.clone()).unwrap_or_default();
    Ok(view_state(s))
}

fn view_remove_bookmark(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "view.removeBookmark";
    let at = bookmark_at(s, CMD, params)?;
    edit_report(s, CMD, |report| {
        if at < report.bookmarks.len() {
            report.bookmarks.remove(at);
        }
        Ok(json!({"bookmarks": report.bookmarks}))
    })
}

fn view_bookmarks(s: &mut Session, _: &Json) -> EngineResult<Json> {
    Ok(json!({"bookmarks": s.report.bookmarks}))
}

fn edit_undo(s: &mut Session, _: &Json) -> EngineResult<Json> {
    let previous = s.undo.pop().ok_or_else(|| bad("edit.undo", "nothing to undo"))?;
    let name = previous.name.clone();
    s.redo.push(crate::Step { report: std::mem::replace(&mut s.report, previous.report), name: previous.name });
    Ok(json!({"undo": s.undo.len(), "redo": s.redo.len(), "step": name}))
}

/// Does again the last change undone.
fn edit_redo(s: &mut Session, _: &Json) -> EngineResult<Json> {
    let next = s.redo.pop().ok_or_else(|| bad("edit.redo", "nothing to redo"))?;
    let name = next.name.clone();
    s.undo.push(crate::Step { report: std::mem::replace(&mut s.report, next.report), name: next.name });
    Ok(json!({"undo": s.undo.len(), "redo": s.redo.len(), "step": name}))
}

/// Applies `f` to a copy of the report and keeps it only if it is still a valid report.
fn edit_report(s: &mut Session, command: &str, f: impl FnOnce(&mut Report) -> EngineResult<Json>) -> EngineResult<Json> {
    let mut report = s.report.clone();
    let out = f(&mut report)?;
    report.validate().map_err(|e| bad(command, e.to_string()))?;
    s.report = report;
    Ok(out)
}

fn band_param<'a>(report: &'a mut Report, command: &str, params: &Json) -> EngineResult<&'a mut reportcraft_model::Band> {
    let name = str_param(command, params, "band")?;
    let names: Vec<String> = report.bands().into_iter().map(|(n, _)| n).collect();
    report.band_mut(name).ok_or_else(|| bad(command, format!("no band `{name}` (bands: {})", names.join(", "))))
}

fn element_param(command: &str, params: &Json) -> EngineResult<reportcraft_model::Element> {
    let value = params.get("element").cloned().ok_or_else(|| bad(command, "`element` is required"))?;
    serde_json::from_value(value).map_err(|e| bad(command, format!("element: {e}")))
}

fn index_param(command: &str, params: &Json, len: usize) -> EngineResult<usize> {
    let index = params.get("index").and_then(Json::as_u64).ok_or_else(|| bad(command, "`index` (integer) is required"))?;
    usize::try_from(index).ok().filter(|i| *i < len).ok_or_else(|| bad(command, format!("no element {index} (the band has {len})")))
}

fn report_set_structure(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.setStructure";
    fn list<T: serde::de::DeserializeOwned>(params: &Json, key: &str) -> EngineResult<Option<Vec<T>>> {
        params.get(key).map(|v| serde_json::from_value(v.clone()).map_err(|e| bad(CMD, format!("{key}: {e}")))).transpose()
    }
    let (groups, sort, formulas, parameters) =
        (list(params, "groups")?, list(params, "sort")?, list(params, "formulas")?, list(params, "parameters")?);
    edit_report(s, CMD, |r| {
        if let Some(g) = groups {
            r.groups = g;
        }
        if let Some(v) = sort {
            r.sort = v;
        }
        if let Some(v) = formulas {
            r.formulas = v;
        }
        if let Some(v) = parameters {
            r.parameters = v;
        }
        Ok(json!({"groups": r.groups.len(), "sort": r.sort.len(), "formulas": r.formulas.len(), "parameters": r.parameters.len()}))
    })
}

/// Sets where the report's rows come from (a saved connection's name and the queries), or clears it.
fn report_set_data(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.setData";
    let data = if params.get("clear").and_then(Json::as_bool) == Some(true) {
        None
    } else {
        let datasets = match params.get("datasets") {
            None | Some(Json::Null) => Vec::new(),
            Some(v) => serde_json::from_value(v.clone()).map_err(|e| bad(CMD, format!("datasets: {e}")))?,
        };
        Some(reportcraft_model::DataBinding {
            connection: str_param(CMD, params, "connection")?.to_owned(),
            query: str_param(CMD, params, "query")?.to_owned(),
            datasets,
        })
    };
    let saved = match &data {
        Some(d) => connection_is_saved(s, &d.connection),
        None => false,
    };
    edit_report(s, CMD, |r| {
        r.data = data;
        Ok(json!({"data": r.data, "saved": saved}))
    })
}

/// Whether this computer has a saved connection of that name.
#[cfg(not(target_arch = "wasm32"))]
fn connection_is_saved(s: &Session, name: &str) -> bool {
    s.with_connections(|c| Ok(c.get(name).is_some())).unwrap_or(false)
}

#[cfg(target_arch = "wasm32")]
fn connection_is_saved(_: &Session, _: &str) -> bool {
    false
}

fn report_set_properties(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.setProperties";
    edit_report(s, CMD, |r| {
        if let Some(t) = params.get("title").and_then(Json::as_str) {
            r.title = t.to_owned();
        }
        if let Some(l) = params.get("locale").and_then(Json::as_str) {
            r.locale = l.to_owned();
        }
        if let Some(page) = params.get("page").and_then(Json::as_object) {
            let mut current = serde_json::to_value(r.page).map_err(|e| EngineError::Internal(e.to_string()))?;
            if let Some(map) = current.as_object_mut() {
                for (k, v) in page {
                    map.insert(k.clone(), v.clone());
                }
            }
            r.page = serde_json::from_value(current).map_err(|e| bad(CMD, format!("page: {e}")))?;
        }
        Ok(json!({"title": r.title, "locale": r.locale}))
    })
}

fn report_set_band(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.setBand";
    edit_report(s, CMD, |r| {
        let band = band_param(r, CMD, params)?;
        if let Some(h) = params.get("height_mm") {
            band.height_mm = h.as_f64().ok_or_else(|| bad(CMD, "`height_mm` must be a number"))?;
        }
        let formula = |key: &str| params.get(key).map(|v| v.as_str().filter(|t| !t.trim().is_empty()).map(str::to_owned));
        if let Some(v) = formula("visible_if") {
            band.visible_if = v;
        }
        if let Some(v) = formula("page_break_before_if") {
            band.page_break_before_if = v;
        }
        if let Some(v) = formula("page_break_after_if") {
            band.page_break_after_if = v;
        }
        match params.get("rows_per_page") {
            Some(Json::Null) => band.rows_per_page = None,
            Some(v) => {
                let n = v.as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad(CMD, "`rows_per_page` must be a whole number or null"))?;
                band.rows_per_page = Some(n);
            }
            None => {}
        }
        if let Some(k) = params.get("keep_with_next").and_then(Json::as_bool) {
            band.keep_with_next = k;
        }
        if let Some(k) = params.get("can_shrink").and_then(Json::as_bool) {
            band.can_shrink = k;
        }
        if let Some(k) = params.get("hide_on_first_page").and_then(Json::as_bool) {
            band.hide_on_first_page = k;
        }
        if let Some(k) = params.get("hide_when_blank").and_then(Json::as_bool) {
            band.hide_when_blank = k;
        }
        if let Some(k) = params.get("fill_rows").and_then(Json::as_bool) {
            band.fill_rows = k;
        }
        Ok(json!({"height_mm": band.height_mm}))
    })
}

fn report_add_element(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.addElement";
    let element = element_param(CMD, params)?;
    edit_report(s, CMD, |r| {
        let band = band_param(r, CMD, params)?;
        band.elements.push(element);
        Ok(json!({"index": band.elements.len() - 1}))
    })
}

fn report_set_element(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.setElement";
    let element = element_param(CMD, params)?;
    let target = params.get("move_to").and_then(Json::as_str).map(str::to_owned);
    edit_report(s, CMD, |r| {
        let band = band_param(r, CMD, params)?;
        let index = index_param(CMD, params, band.elements.len())?;
        match target {
            None => {
                if let Some(slot) = band.elements.get_mut(index) {
                    *slot = element;
                }
                Ok(json!({"band": params["band"], "index": index}))
            }
            Some(other) => {
                band.elements.remove(index);
                let to = r.band_mut(&other).ok_or_else(|| bad(CMD, format!("no band `{other}`")))?;
                to.elements.push(element);
                Ok(json!({"band": other, "index": to.elements.len() - 1}))
            }
        }
    })
}

fn report_remove_element(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.removeElement";
    edit_report(s, CMD, |r| {
        let band = band_param(r, CMD, params)?;
        let index = index_param(CMD, params, band.elements.len())?;
        band.elements.remove(index);
        Ok(json!({"removed": index}))
    })
}

/// Most elements the commands on several elements (`report.addElements`, `report.setElements`…)
/// take at once.
const MAX_ELEMENTS_AT_ONCE: usize = 4_096;

/// The `elements` list of a command on several elements, within the cap.
fn element_list<'p>(command: &str, params: &'p Json) -> EngineResult<&'p Vec<Json>> {
    let list = params.get("elements").and_then(Json::as_array).ok_or_else(|| bad(command, "`elements` (a list) is required"))?;
    if list.len() > MAX_ELEMENTS_AT_ONCE {
        return Err(bad(command, format!("at most {MAX_ELEMENTS_AT_ONCE} elements at once")));
    }
    Ok(list)
}

fn report_add_elements(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.addElements";
    let grow = params.get("grow_bands").and_then(Json::as_bool).unwrap_or(false);
    let mut added = Vec::new();
    for item in element_list(CMD, params)? {
        added.push((item, element_param(CMD, item)?));
    }
    edit_report(s, CMD, |r| {
        let mut places = Vec::with_capacity(added.len());
        for (item, element) in added {
            let band = band_param(r, CMD, item)?;
            if grow {
                band.height_mm = band.height_mm.max(element.y_mm + element.height_mm.max(0.0));
            }
            band.elements.push(element);
            places.push(json!({"band": item["band"], "index": band.elements.len() - 1}));
        }
        Ok(json!({"elements": places}))
    })
}

fn report_set_elements(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.setElements";
    let list = element_list(CMD, params)?;
    let mut changes = Vec::with_capacity(list.len());
    for item in list {
        changes.push((str_param(CMD, item, "band")?.to_owned(), item.clone(), element_param(CMD, item)?));
    }
    edit_report(s, CMD, |r| {
        for (name, item, element) in changes {
            let band = band_param(r, CMD, &json!({"band": name}))?;
            let index = index_param(CMD, &item, band.elements.len())?;
            if let Some(slot) = band.elements.get_mut(index) {
                *slot = element;
            }
        }
        Ok(json!({"changed": list.len()}))
    })
}

fn report_remove_elements(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.removeElements";
    let list = element_list(CMD, params)?;
    edit_report(s, CMD, |r| {
        let mut gone: std::collections::BTreeMap<String, std::collections::BTreeSet<usize>> = Default::default();
        for item in list {
            let band = band_param(r, CMD, item)?;
            let index = index_param(CMD, item, band.elements.len())?;
            gone.entry(str_param(CMD, item, "band")?.to_owned()).or_default().insert(index);
        }
        let mut removed = 0;
        for (name, indexes) in &gone {
            let band = band_param(r, CMD, &json!({"band": name}))?;
            // From the last, so the indexes still name the elements they named.
            for index in indexes.iter().rev() {
                band.elements.remove(*index);
                removed += 1;
            }
        }
        Ok(json!({"removed": removed}))
    })
}

/// The distinct elements an `elements` list names, as listed, each with its band's name and index.
fn listed_elements(r: &mut Report, command: &str, list: &[Json]) -> EngineResult<Vec<(String, usize, reportcraft_model::Element)>> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let band = band_param(r, command, item)?;
        let index = index_param(command, item, band.elements.len())?;
        let element = band.elements.get(index).cloned().ok_or_else(|| bad(command, format!("no element {index}")))?;
        let name = str_param(command, item, "band")?.to_owned();
        if seen.insert((name.clone(), index)) {
            out.push((name, index, element));
        }
    }
    Ok(out)
}

/// Puts elements back at their places in their bands; answers how many changed.
fn put_back(r: &mut Report, command: &str, elements: Vec<(String, usize, reportcraft_model::Element)>) -> EngineResult<usize> {
    let mut changed = 0;
    for (name, index, element) in elements {
        let band = band_param(r, command, &json!({"band": name}))?;
        if let Some(slot) = band.elements.get_mut(index)
            && *slot != element
        {
            *slot = element;
            changed += 1;
        }
    }
    Ok(changed)
}

/// An element's start and length across the page (left edge, width) or down its band (top, height).
fn extent(e: &reportcraft_model::Element, across: bool) -> (f64, f64) {
    if across { (e.x_mm, e.width_mm) } else { (e.y_mm, e.height_mm) }
}

/// Moves an element to start at `start` mm across or down, to the thousandth of a millimetre and
/// never past its band's left or top edge.
fn place(e: &mut reportcraft_model::Element, across: bool, start: f64) {
    let start = ((start * 1_000.0).round() / 1_000.0).max(0.0);
    if across {
        e.x_mm = start;
    } else {
        e.y_mm = start;
    }
}

/// Where the elements start and end together across or down: the lowest start and highest end.
fn outer_edges(elements: &[(String, usize, reportcraft_model::Element)], across: bool) -> (f64, f64) {
    elements
        .iter()
        .map(|(_, _, e)| extent(e, across))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), (start, len)| (low.min(start), high.max(start + len)))
}

fn report_align_elements(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.alignElements";
    let list = element_list(CMD, params)?;
    let edge = str_param(CMD, params, "edge")?;
    let across = match edge {
        "left" | "center" | "right" => true,
        "top" | "middle" | "bottom" => false,
        other => return Err(bad(CMD, format!("`edge` is left, center, right, top, middle or bottom, not `{other}`"))),
    };
    edit_report(s, CMD, |r| {
        let mut elements = listed_elements(r, CMD, list)?;
        if elements.len() < 2 {
            return Err(bad(CMD, "two elements at least are lined up"));
        }
        let (low, high) = outer_edges(&elements, across);
        for (_, _, e) in &mut elements {
            let (_, len) = extent(e, across);
            let start = match edge {
                "left" | "top" => low,
                "right" | "bottom" => high - len,
                _ => (low + high - len) / 2.0,
            };
            place(e, across, start);
        }
        Ok(json!({"changed": put_back(r, CMD, elements)?}))
    })
}

fn report_distribute_elements(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.distributeElements";
    let list = element_list(CMD, params)?;
    let across = match str_param(CMD, params, "axis")? {
        "horizontal" => true,
        "vertical" => false,
        other => return Err(bad(CMD, format!("`axis` is horizontal or vertical, not `{other}`"))),
    };
    edit_report(s, CMD, |r| {
        let mut elements = listed_elements(r, CMD, list)?;
        if elements.len() < 3 {
            return Err(bad(CMD, "three elements at least are spaced out"));
        }
        let centre = |e: &reportcraft_model::Element| {
            let (start, len) = extent(e, across);
            start + len / 2.0
        };
        // In the order of their centres, as listed when two share one.
        elements.sort_by(|a, b| centre(&a.2).total_cmp(&centre(&b.2)));
        let (low, high) = outer_edges(&elements, across);
        let lengths: f64 = elements.iter().map(|(_, _, e)| extent(e, across).1).sum();
        let gaps = elements.len().saturating_sub(1).max(1) as f64;
        let gap = (high - low - lengths) / gaps;
        let mut at = low;
        for (_, _, e) in &mut elements {
            let (_, len) = extent(e, across);
            // Elements wider together than the room (a negative gap) stay within the outer edges.
            place(e, across, at.min(high - len).max(low));
            at += len + gap;
        }
        Ok(json!({"changed": put_back(r, CMD, elements)?}))
    })
}

fn report_parameters(s: &mut Session, _: &Json) -> EngineResult<Json> {
    serde_json::to_value(&s.report.parameters).map(|p| json!({"parameters": p})).map_err(|e| EngineError::Internal(e.to_string()))
}

/// The `params` object of a command as supplied values: a string, number or boolean is one value,
/// an array several, `null` none.
fn supplied_values(params: &Json) -> std::collections::BTreeMap<String, Vec<String>> {
    let one = |v: &Json| match v {
        Json::Null => None,
        Json::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    };
    params
        .get("params")
        .and_then(Json::as_object)
        .map(|map| {
            map.iter()
                .map(|(k, v)| {
                    let values = match v {
                        Json::Array(items) => items.iter().take(reportcraft_model::MAX_VALUES + 1).filter_map(one).collect(),
                        other => one(other).into_iter().collect(),
                    };
                    (k.clone(), values)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The report's parameters resolved for one run, or the problems as a parameter error.
pub(crate) fn resolve_parameters(
    s: &Session,
    command: &str,
    params: &Json,
) -> EngineResult<std::collections::BTreeMap<String, reportcraft_model::ParamValue>> {
    reportcraft_model::resolve_parameters(&s.report.parameters, &supplied_values(params))
        .map_err(|problems| bad(command, problems.iter().map(|d| d.message.as_str()).collect::<Vec<_>>().join("; ")))
}

/// The session's cancel flag, with the render's time limit (`timeoutSeconds`) on native builds.
#[cfg(not(target_arch = "wasm32"))]
fn render_limit(s: &Session, params: &Json) -> reportcraft_core::Cancel {
    let seconds = params.get("timeoutSeconds").and_then(Json::as_u64).unwrap_or(120).clamp(1, 3_600);
    s.cancel().with_time_limit(std::time::Duration::from_secs(seconds))
}

#[cfg(target_arch = "wasm32")]
fn render_limit(s: &Session, _: &Json) -> reportcraft_core::Cancel {
    s.cancel().clone()
}

/// The laid-out document as PDF, base64-encoded, with the fonts used and any warnings.
#[cfg(not(target_arch = "wasm32"))]
fn render_pdf(s: &Session, doc: &reportcraft_layout::Document, cancel: &reportcraft_core::Cancel) -> EngineResult<Json> {
    let fonts = reportcraft_pdf::Fonts::find()?;
    let producer = concat!("ReportCraft ", env!("CARGO_PKG_VERSION"));
    let pdf = reportcraft_pdf::to_pdf(doc, &fonts, producer, cancel)?;
    Ok(json!({
        "pages": doc.pages.len(),
        "pdfBase64": crate::base64::encode(&pdf.bytes),
        "bytes": pdf.bytes.len(),
        "fonts": {"regular": fonts.source.regular, "bold": fonts.source.bold},
        "warnings": pdf.warnings,
        "refreshedAt": s.refreshed_at,
    }))
}

#[cfg(target_arch = "wasm32")]
fn render_pdf(_: &Session, _: &reportcraft_layout::Document, _: &reportcraft_core::Cancel) -> EngineResult<Json> {
    Err(bad("report.render", "PDF export needs font files, not available in the browser build yet"))
}

/// The laid-out document as XLSX or DOCX, base64-encoded (`xlsxBase64`, `docxBase64`), with
/// what the file couldn't hold.
#[cfg(not(target_arch = "wasm32"))]
fn render_office(s: &Session, doc: &reportcraft_layout::Document, format: &str, cancel: &reportcraft_core::Cancel) -> EngineResult<Json> {
    let out = if format == "xlsx" { reportcraft_office::to_xlsx(doc, cancel)? } else { reportcraft_office::to_docx(doc, cancel)? };
    let mut result = json!({
        "pages": doc.pages.len(),
        "bytes": out.bytes.len(),
        "warnings": out.warnings,
        "refreshedAt": s.refreshed_at,
    });
    if let Some(map) = result.as_object_mut() {
        map.insert(format!("{format}Base64"), json!(crate::base64::encode(&out.bytes)));
    }
    Ok(result)
}

#[cfg(target_arch = "wasm32")]
fn render_office(_: &Session, _: &reportcraft_layout::Document, format: &str, _: &reportcraft_core::Cancel) -> EngineResult<Json> {
    Err(bad("report.render", format!("{format} export is not available in the browser build yet")))
}

/// The report's detail rows as an XLSX table, base64-encoded (`xlsxBase64`).
#[cfg(not(target_arch = "wasm32"))]
fn render_table(s: &Session, table: &reportcraft_layout::DataTable, cancel: &reportcraft_core::Cancel) -> EngineResult<Json> {
    let out = reportcraft_office::table_to_xlsx(table, cancel)?;
    Ok(json!({
        "rows": table.rows.len(),
        "columns": table.columns.iter().map(|c| c.label.clone()).collect::<Vec<_>>(),
        "bytes": out.bytes.len(),
        "warnings": out.warnings,
        "refreshedAt": s.refreshed_at,
        "xlsxBase64": crate::base64::encode(&out.bytes),
    }))
}

/// The detail rows as CSV text, with the separator asked for (`,` by default).
fn render_csv(s: &Session, table: &reportcraft_layout::DataTable, params: &Json) -> EngineResult<Json> {
    let separator = match params.get("separator") {
        None | Some(Json::Null) => ',',
        Some(v) => match v.as_str() {
            Some(",") => ',',
            Some(";") => ';',
            Some("\t" | "tab") => '\t',
            Some("|") => '|',
            _ => return Err(bad("report.render", "`separator` must be \",\", \";\", \"tab\" or \"|\"")),
        },
    };
    let csv = table.to_csv(separator);
    Ok(json!({
        "rows": table.rows.len(),
        "columns": table.columns.iter().map(|c| c.label.clone()).collect::<Vec<_>>(),
        "bytes": csv.len(),
        "refreshedAt": s.refreshed_at,
        "csv": csv,
    }))
}

#[cfg(target_arch = "wasm32")]
fn render_table(_: &Session, _: &reportcraft_layout::DataTable, _: &reportcraft_core::Cancel) -> EngineResult<Json> {
    Err(bad("report.render", "xlsx export is not available in the browser build yet"))
}

/// The system's printers (CUPS queues, or the Windows spooler's printers).
#[cfg(not(target_arch = "wasm32"))]
fn file_printers(_: &mut Session, _: &Json) -> EngineResult<Json> {
    let printers: Vec<Json> =
        craft_print::printers().into_iter().map(|p| json!({"name": p.name, "description": p.description, "default": p.default})).collect();
    let backend = match craft_print::backend() {
        Some(craft_print::Backend::Cups) => Some("cups"),
        Some(craft_print::Backend::WindowsPdf) => Some("windows"),
        None => None,
    };
    Ok(json!({"printers": printers, "backend": backend}))
}

#[cfg(target_arch = "wasm32")]
fn file_printers(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Ok(json!({"printers": [], "backend": null}))
}

/// The print job the parameters ask for.
#[cfg(not(target_arch = "wasm32"))]
fn print_job(s: &Session, params: &Json) -> EngineResult<craft_print::Job> {
    const CMD: &str = "file.print";
    let flag = |name: &str, default: bool| params.get(name).and_then(Json::as_bool).unwrap_or(default);
    let copies = match params.get("copies") {
        None | Some(Json::Null) => 1,
        Some(v) => v.as_u64().filter(|n| (1..=99).contains(n)).ok_or_else(|| bad(CMD, "`copies` must be a whole number from 1 to 99"))?,
    };
    let duplex = match params.get("duplex").and_then(Json::as_str) {
        None => None,
        Some("off") => Some(craft_print::Duplex::Off),
        Some("long") => Some(craft_print::Duplex::LongEdge),
        Some("short") => Some(craft_print::Duplex::ShortEdge),
        Some(other) => return Err(bad(CMD, format!("`duplex` is off, long or short, not `{other}`"))),
    };
    let printer = params.get("printer").and_then(Json::as_str).map(str::to_owned);
    if printer.as_deref().is_some_and(|p| p.is_empty() || p.len() > 256 || p.chars().any(char::is_control)) {
        return Err(bad(CMD, "`printer` must be a printer name (see file.printers)"));
    }
    Ok(craft_print::Job {
        printer,
        copies: u32::try_from(copies).unwrap_or(1),
        collate: flag("collate", true),
        duplex,
        scaling: if flag("fit", false) { craft_print::Scaling::ShrinkToFit } else { craft_print::Scaling::Exact },
        grayscale: flag("grayscale", false),
        title: s.report.title.chars().filter(|c| !c.is_control()).take(200).collect(),
        options: Vec::new(),
    })
}

/// Renders the report to PDF and hands it to the system spooler, only with `"confirm": true`;
/// otherwise says what would be printed.
#[cfg(not(target_arch = "wasm32"))]
fn file_print(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "file.print";
    let confirmed = confirmed(s, CMD, params)?;
    let job = print_job(s, params)?;
    let command = craft_print::command_preview(&job).map_err(|e| reportcraft_core::Error::Unsupported(e.to_string()))?;
    let resolved = resolve_parameters(s, CMD, params)?;
    let mut values: Params = resolved.iter().map(|(k, v)| (k.clone(), v.display())).collect();
    if let Some(at) = &s.refreshed_at {
        values.insert(reportcraft_layout::REFRESHED_AT.to_owned(), at.clone());
    }
    if let Some(now) = now_local() {
        values.insert(reportcraft_layout::PRINTED_AT.to_owned(), now);
    }
    skip_labels(CMD, params, &mut values)?;
    let files = picture_files(s);
    let mut doc = reportcraft_layout::render_view(&s.report, &s.rows, &s.datasets, &values, &render_limit(s, params), files.as_ref(), &s.filters)?;
    let total = doc.pages.len();
    if let Some(spec) = params.get("pages").and_then(Json::as_str) {
        doc = reportcraft_layout::select_pages(&doc, spec)?;
    }
    let fonts = reportcraft_pdf::Fonts::find()?;
    let pdf = reportcraft_pdf::to_pdf(&doc, &fonts, concat!("ReportCraft ", env!("CARGO_PKG_VERSION")), &render_limit(s, params))?;
    let spooler = if confirmed {
        Some(craft_print::submit(&pdf.bytes, &job).map_err(|e| reportcraft_core::Error::Io(format!("printing: {e}")))?)
    } else {
        None
    };
    Ok(json!({
        "submitted": confirmed,
        "spooler": spooler,
        "printer": job.printer,
        "pages": doc.pages.len(),
        "of": total,
        "copies": job.copies,
        "command": command,
        "warnings": doc.warnings.iter().chain(&pdf.warnings).collect::<Vec<_>>(),
    }))
}

#[cfg(target_arch = "wasm32")]
fn file_print(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("printing is not available in the browser build yet: export a PDF and print it".into()).into())
}

fn report_render(s: &mut Session, params: &Json) -> EngineResult<Json> {
    let resolved = resolve_parameters(s, "report.render", params)?;
    let mut values: Params = resolved.iter().map(|(k, v)| (k.clone(), v.display())).collect();
    // Parameter names are letters, digits and `_`, so these can't clash with one.
    if let Some(at) = &s.refreshed_at {
        values.insert(reportcraft_layout::REFRESHED_AT.to_owned(), at.clone());
    }
    if let Some(now) = now_local() {
        values.insert(reportcraft_layout::PRINTED_AT.to_owned(), now);
    }
    let format = params.get("format").and_then(Json::as_str).unwrap_or("html");
    if !["html", "pdf", "json", "xlsx", "docx", "csv"].contains(&format) {
        return Err(bad("report.render", format!("unknown format `{format}` (html, pdf, xlsx, docx, csv or json)")));
    }
    let pages = params.get("pages").and_then(Json::as_str).map(str::trim).filter(|p| !p.is_empty());
    if pages.is_some() && (format == "xlsx" || format == "csv") {
        return Err(bad("report.render", format!("{format} has no pages: `pages` is for html, pdf, docx and json")));
    }
    if params.get("skipLabels").is_some_and(|v| !v.is_null()) && (format == "xlsx" || format == "csv") {
        return Err(bad("report.render", format!("{format} has no label sheet: `skipLabels` is for html, pdf, docx and json")));
    }
    skip_labels("report.render", params, &mut values)?;
    let data_only = params.get("dataOnly").and_then(Json::as_bool).unwrap_or(false);
    if params.get("interactive").and_then(Json::as_bool).unwrap_or(false) {
        return render_interactive(s, (format, pages.is_some(), data_only), &values, params);
    }
    if format == "csv" && !data_only {
        return Err(bad("report.render", "csv writes the detail rows only: add \"dataOnly\": true"));
    }
    if data_only {
        if format != "xlsx" && format != "csv" {
            return Err(bad("report.render", "`dataOnly` is for the xlsx and csv formats"));
        }
        let table = reportcraft_layout::detail_table(&s.report, &s.shown_rows(), &s.datasets, &values, &render_limit(s, params))?;
        if format == "csv" {
            return render_csv(s, &table, params);
        }
        return render_table(s, &table, &render_limit(s, params));
    }
    // A spreadsheet isn't paginated: one continuous sheet, the page header once at the top.
    let files = picture_files(s);
    let mut doc = if format == "xlsx" {
        reportcraft_layout::render_continuous_view(&s.report, &s.rows, &s.datasets, &values, &render_limit(s, params), files.as_ref(), &s.filters)?
    } else {
        reportcraft_layout::render_view(&s.report, &s.rows, &s.datasets, &values, &render_limit(s, params), files.as_ref(), &s.filters)?
    };
    // Some pages only, numbered as in the whole report ("page 3 / 5" stays so).
    if let Some(spec) = pages {
        doc = reportcraft_layout::select_pages(&doc, spec)?;
    }
    match format {
        "html" => Ok(json!({"pages": doc.pages.len(), "html": to_html(&doc), "warnings": doc.warnings, "refreshedAt": s.refreshed_at})),
        "pdf" => render_pdf(s, &doc, &render_limit(s, params)).map(|r| with_layout_warnings(r, &doc)),
        "xlsx" | "docx" => render_office(s, &doc, format, &render_limit(s, params)).map(|r| with_layout_warnings(r, &doc)),
        _ => serde_json::to_value(&doc).map_err(|e| EngineError::Internal(e.to_string())),
    }
}

/// An HTML page whose clicks filter the report: every view a click shows laid out ahead.
fn render_interactive(s: &Session, (format, paged, data_only): (&str, bool, bool), values: &Params, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "report.render";
    if format != "html" || data_only {
        return Err(bad(CMD, "`interactive` is for the html format"));
    }
    if paged {
        return Err(bad(CMD, "an interactive page keeps every page: leave `pages` out"));
    }
    let files = picture_files(s);
    let page = reportcraft_layout::interactive_html(&s.report, &s.rows, &s.datasets, values, &render_limit(s, params), files.as_ref(), &s.filters)?;
    Ok(json!({"pages": page.pages, "views": page.views, "html": page.html, "warnings": page.warnings, "refreshedAt": s.refreshed_at}))
}

/// Puts `"skipLabels"` (label positions already used on the first sheet) into the render values.
fn skip_labels(command: &str, params: &Json, values: &mut Params) -> EngineResult<()> {
    match params.get("skipLabels") {
        None | Some(Json::Null) => Ok(()),
        Some(v) => {
            let n = v.as_u64().filter(|&n| n <= 100_000).ok_or_else(|| bad(command, "`skipLabels` must be a whole number from 0"))?;
            values.insert(reportcraft_layout::SKIP_LABELS.to_owned(), n.to_string());
            Ok(())
        }
    }
}

/// `result` with the layout's warnings before the writer's.
fn with_layout_warnings(mut result: Json, doc: &reportcraft_layout::Document) -> Json {
    if doc.warnings.is_empty() {
        return result;
    }
    let writer = result.get("warnings").and_then(Json::as_array).cloned().unwrap_or_default();
    if let Some(map) = result.as_object_mut() {
        map.insert("warnings".to_owned(), Json::Array(doc.warnings.iter().map(|w| json!(w)).chain(writer).collect()));
    }
    result
}

/// The picture files image fields may name: the session's picture folder, if it has one that can
/// be read (else none, with a note in the log).
#[cfg(not(target_arch = "wasm32"))]
fn picture_files(s: &Session) -> Box<dyn reportcraft_layout::PictureFiles> {
    match s.pictures().map(crate::pictures::FolderPictures::new) {
        Some(Ok(files)) => Box::new(files),
        Some(Err(e)) => {
            log::warn!("pictures: {e}");
            Box::new(reportcraft_layout::NoPictureFiles)
        }
        None => Box::new(reportcraft_layout::NoPictureFiles),
    }
}

#[cfg(target_arch = "wasm32")]
fn picture_files(_: &Session) -> Box<dyn reportcraft_layout::PictureFiles> {
    Box::new(reportcraft_layout::NoPictureFiles)
}

#[cfg(not(target_arch = "wasm32"))]
fn data_set_picture_folder(s: &mut Session, params: &Json) -> EngineResult<Json> {
    const CMD: &str = "data.setPictureFolder";
    match params.get("path").and_then(Json::as_str).map(str::trim).filter(|p| !p.is_empty()) {
        Some(path) => {
            raw_source_allowed(s, CMD)?;
            crate::pictures::FolderPictures::new(std::path::Path::new(path))?;
            s.picture_folder = Some(std::path::PathBuf::from(path));
        }
        None => s.picture_folder = None,
    }
    let from = if s.picture_folder.is_some() {
        "set"
    } else if s.connection_pictures.is_some() {
        "connection"
    } else {
        "none"
    };
    Ok(json!({"folder": s.pictures().map(|p| p.display().to_string()), "from": from}))
}

#[cfg(target_arch = "wasm32")]
fn data_set_picture_folder(_: &mut Session, _: &Json) -> EngineResult<Json> {
    Err(reportcraft_core::Error::Unsupported("picture folders are not available in the web build".into()).into())
}
