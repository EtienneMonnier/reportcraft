//! The ReportCraft designer (L6): a banded canvas of the open report and a live preview of its
//! pages, in egui. Every action goes through an engine command (`Session::execute`), as the CLI
//! and the MCP server do; the designer only shows the session and asks for files.
//!
//! File dialogs belong to the application: the designer asks through [`Dialogs`], which the
//! desktop app implements with the system's dialogs and tests with fixed answers.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

#[macro_use]
mod i18n;
mod canvas;
mod chooser;
mod clipboard;
mod forms;
mod nudge;
mod pictures;
mod preview;
mod props;
mod structure;

pub use i18n::{language, set_language};

use std::path::{Path, PathBuf};

use reportcraft_engine::{Access, Session, find_command};
use reportcraft_layout::Document;
use serde_json::{Value as Json, json};

const UNDO: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Z);
const REDO: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT), egui::Key::Z);
const REDO_Y: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Y);
// The system's own: the window turns them into egui's copy, cut and paste events.
const CUT: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::X);
const COPY: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::C);
const PASTE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::V);
const DUPLICATE: egui::KeyboardShortcut = egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::D);

/// Where the designer asks for files.
pub trait Dialogs {
    /// A file to open, of one of these extensions (without dots).
    fn open(&self, title: &str, extensions: &[&str]) -> Option<PathBuf>;
    /// Where to save, suggesting `name`.
    fn save(&self, title: &str, extension: &str, name: &str) -> Option<PathBuf>;
}

/// No dialog: every question is cancelled (tests, a headless run).
pub struct NoDialogs;

impl Dialogs for NoDialogs {
    fn open(&self, _: &str, _: &[&str]) -> Option<PathBuf> {
        None
    }

    fn save(&self, _: &str, _: &str, _: &str) -> Option<PathBuf> {
        None
    }
}

/// The last rendering of the report, for the revision of the session it was made from.
#[derive(Default)]
struct Preview {
    revision: Option<u64>,
    document: Option<Document>,
    error: Option<String>,
}

/// Loading rows from a saved connection: which one, the query, and whether the report keeps them.
#[derive(Default)]
struct SavedQuery {
    name: String,
    query: String,
    keep: bool,
}

impl SavedQuery {
    /// The form, filled with the report's own connection and query when it has them.
    fn of(report: &reportcraft_model::Report) -> Self {
        match &report.data {
            Some(d) => Self { name: d.connection.clone(), query: d.query.clone(), keep: true },
            None => Self { keep: true, ..Self::default() },
        }
    }
}

/// The designer window's state.
/// The CSV export's separators: menu label, then `report.render`'s `separator`.
const CSV_SEPARATORS: [(&str, &str); 4] =
    [("Comma…", ","), ("Semicolon (spreadsheets in French, German…)…", ";"), ("Tab…", "tab"), ("Vertical bar…", "|")];

pub struct Designer {
    session: Session,
    dialogs: Box<dyn Dialogs>,
    /// The report file, once opened or saved.
    path: Option<PathBuf>,
    /// What the rows came from, for the status bar.
    data: String,
    status: String,
    /// Raised by every command that changes the session; the preview follows it.
    revision: u64,
    preview: Preview,
    /// Canvas pixels per millimetre.
    zoom: f32,
    /// The selected element: band name and index; with several selected, the last clicked (the
    /// one the properties panel edits).
    selected: Option<(String, usize)>,
    /// The other selected elements, valid for the revision in `more_revision` only: any other
    /// change to the report may have moved indexes, and leaves `selected` alone.
    more_selected: Vec<(String, usize)>,
    more_revision: u64,
    /// The selected band, when no element is.
    selected_band: Option<String>,
    canvas: canvas::State,
    /// The properties panel's working copy, for the revision it was taken at.
    draft: Option<(u64, Draft)>,
    saved_query: Option<SavedQuery>,
    /// The structure window's working copy, while it is open.
    structure: Option<structure::Draft>,
    /// The values given to the report's parameters, for the preview and the exports.
    param_values: std::collections::BTreeMap<String, String>,
    /// The pages the PDF, HTML and Word exports keep ("1-3,5"); empty for all.
    export_pages: String,
    /// Label positions already used on the first sheet, for the PDF, HTML and Word exports of a
    /// report in columns (a sheet of labels).
    export_skip_labels: u32,
    print: Option<forms::Print>,
    connections: Option<forms::Connections>,
    /// The choices of a drop-down or range slicer clicked in the preview, while they are open.
    chooser: Option<chooser::Chooser>,
    /// The name the viewer's filters are saved under as a bookmark, as it is being typed.
    bookmark_name: String,
    /// The element copied or cut, for Paste.
    clipboard: Option<clipboard::Clipboard>,
    /// The interface language chosen from the View menu and kept in the settings; `None` while the
    /// designer follows the system's (or `--lang`).
    saved_language: Option<String>,
}

/// What the properties panel edits.
enum Draft {
    Element(String, usize, Box<reportcraft_model::Element>),
    Band(String, reportcraft_model::Band),
    Report(props::ReportDraft),
}

impl Designer {
    pub fn new(session: Session, dialogs: Box<dyn Dialogs>) -> Self {
        Self {
            session,
            dialogs,
            path: None,
            data: String::new(),
            status: String::new(),
            revision: 0,
            preview: Preview::default(),
            zoom: 3.5,
            selected: None,
            more_selected: Vec::new(),
            more_revision: 0,
            selected_band: None,
            canvas: canvas::State::default(),
            draft: None,
            saved_query: None,
            structure: None,
            param_values: std::collections::BTreeMap::new(),
            export_pages: String::new(),
            export_skip_labels: 0,
            print: None,
            connections: None,
            chooser: None,
            bookmark_name: String::new(),
            clipboard: None,
            saved_language: None,
        }
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The status line (the last error, or what the last action did).
    pub fn status(&self) -> &str {
        &self.status
    }

    /// The pages the preview shows, rendering the report again if it changed.
    pub fn preview(&mut self) -> Result<&Document, String> {
        self.refresh_preview();
        match (&self.preview.document, &self.preview.error) {
            (_, Some(e)) => Err(e.clone()),
            (Some(doc), None) => Ok(doc),
            (None, None) => Err("nothing rendered yet".into()),
        }
    }

    /// Runs an engine command; a failure goes to the status line. Commands that change the
    /// session make the preview render again.
    pub fn run(&mut self, id: &str, params: Json) -> Option<Json> {
        self.run_as(id, params, None)
    }

    /// `run`, naming the edit for the undo and redo menus ("Move element").
    fn run_as(&mut self, id: &str, params: Json, step: Option<&str>) -> Option<Json> {
        match self.session.execute_as(id, &params, step) {
            Ok(v) => {
                if find_command(id).is_some_and(|c| c.access == Access::Edit) {
                    self.revision += 1;
                }
                Some(v)
            }
            Err(e) => {
                self.status = e.to_string();
                None
            }
        }
    }

    /// A request from the control channel: an engine command run as an agent would (saved
    /// connections only, no confirmed external action), or `ui.state`. The window shows the
    /// result as if the person had done it.
    pub fn control(&mut self, method: &str, params: &Json) -> Result<Json, String> {
        if method == "ui.state" {
            return Ok(self.state());
        }
        if method == "ui.window" {
            match params.get("name").and_then(Json::as_str) {
                Some("structure") => self.structure = Some(structure::Draft::of(&self.session.report)),
                Some("saved_query") => self.saved_query = Some(SavedQuery::of(&self.session.report)),
                Some("print") => self.open_print(),
                Some("connections") => self.open_connections(),
                other => return Err(format!("ui.window: unknown window {other:?} (structure, saved_query)")),
            }
            return Ok(json!({"opened": params["name"]}));
        }
        if find_command(method).is_none() {
            return Err(format!("unknown method `{method}` (an engine command id, ui.state, ui.window, ui.screenshot or app.quit)"));
        }
        let person = self.session.policy;
        self.session.policy = reportcraft_engine::Policy::AGENT;
        let result = self.session.execute(method, params);
        self.session.policy = person;
        match result {
            Ok(v) => {
                if find_command(method).is_some_and(|c| c.access == Access::Edit) {
                    self.revision += 1;
                }
                self.status = format!("{method} (control channel)");
                Ok(v)
            }
            Err(e) => {
                self.status = e.to_string();
                Err(e.to_string())
            }
        }
    }

    /// What the window shows: the file, the data, the selection, the status, the history.
    pub fn state(&self) -> Json {
        let (undo, redo) = self.session.history();
        json!({
            "title": self.session.report.title,
            "path": self.path.as_ref().map(|p| p.display().to_string()),
            "data": self.data,
            "status": self.status,
            "selected": self.selected.as_ref().map(|(b, i)| json!({"band": b, "index": i})),
            "selection": self.selection().iter().map(|(b, i)| json!({"band": b, "index": i})).collect::<Vec<_>>(),
            "selectedBand": self.selected_band,
            "zoom": self.zoom,
            "undo": undo,
            "redo": redo,
        })
    }

    /// Opens the built-in sample with its data.
    pub fn open_sample(&mut self, name: &str) {
        if let Some(r) = self.run("file.openSample", json!({"name": name})) {
            self.path = None;
            self.selected = None;
            self.data = tf!("sample `{name}`, {n} rows", name = name, n = r["rows"]);
            self.status = tf!("opened the sample `{name}`", name = name);
        }
    }

    /// Opens a report file (`*.rcr.json`).
    pub fn open_report(&mut self, path: &Path) {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                if self.run("report.load", json!({"json": text})).is_some() {
                    self.path = Some(path.to_owned());
                    self.selected = None;
                    // A report that names its data brings it along.
                    if self.session.report.data.is_some() && !self.load_report_data() {
                        let error = std::mem::take(&mut self.status);
                        self.status = tf!("opened {file}; its data was not loaded: {error}", file = path.display(), error = error);
                    } else {
                        self.status = tf!("opened {file}", file = path.display());
                    }
                }
            }
            Err(e) => self.status = format!("{}: {e}", path.display()),
        }
    }

    /// Imports an Odoo QWeb template (`*.xml`) as a new report previewed on its sample rows; what
    /// wasn't converted goes to the status line, by template line.
    pub fn import_qweb(&mut self, path: &Path) {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                self.status = format!("{}: {e}", path.display());
                return;
            }
        };
        let Some(r) = self.run("file.importQweb", json!({"xml": text})) else { return };
        self.path = None;
        self.selected = None;
        self.selected_band = None;
        self.data = tf!("sample rows of {file}, {n} rows", file = path.display(), n = r["rows"]);
        let notes: Vec<String> = r["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| format!("{}: {}", d["location"].as_str().unwrap_or(""), d["message"].as_str().unwrap_or("")))
            .collect();
        let imported = tf!("imported {file}", file = path.display());
        self.status = if notes.is_empty() { imported } else { format!("{imported} · {}", notes.join(" · ")) };
    }

    /// Loads a CSV file as the report's rows.
    pub fn load_csv(&mut self, path: &Path) {
        match std::fs::read_to_string(path) {
            Ok(text) => {
                if let Some(r) = self.run("data.loadCsv", json!({"csv": text})) {
                    self.data = tf!("{file}, {n} rows", file = path.display(), n = r["rows"]);
                    self.status = tf!("loaded {file}", file = path.display());
                }
            }
            Err(e) => self.status = format!("{}: {e}", path.display()),
        }
    }

    /// Loads the rows the report names (its saved connection and queries), with the parameters'
    /// values. False, with the reason in the status line, when they couldn't be loaded.
    pub fn load_report_data(&mut self) -> bool {
        let Some(name) = self.session.report.data.as_ref().map(|d| d.connection.clone()) else { return false };
        let Some(r) = self.run("data.loadReportData", json!({"params": self.param_values})) else { return false };
        self.data = tf!("connection `{name}`, {n} rows", name = name, n = r["rows"]);
        self.status = tf!("loaded {n} rows from `{name}`", name = name, n = r["rows"]);
        true
    }

    /// Loads rows through a saved connection (its kind decides SQLite, PostgreSQL or SQL Server);
    /// with `keep`, the report then names that connection and query as its data.
    pub fn load_saved(&mut self, name: &str, query: &str, keep: bool) {
        let kind = self
            .run("data.connections", json!({}))
            .and_then(|r| r["connections"].as_array()?.iter().find(|c| c["name"] == json!(name))?["kind"].as_str().map(str::to_owned));
        let command = match kind.as_deref() {
            Some("sqlite") => "data.loadSqlite",
            Some("postgres") => "data.loadPostgres",
            Some("sqlserver") => "data.loadSqlServer",
            _ => {
                self.status = format!("no saved connection `{name}`");
                return;
            }
        };
        if let Some(r) = self.run(command, json!({"saved": name, "query": query, "params": self.param_values})) {
            self.data = tf!("connection `{name}`, {n} rows", name = name, n = r["rows"]);
            self.status = tf!("loaded {n} rows from `{name}`", name = name, n = r["rows"]);
            if keep {
                // Subreport queries stay with the report.
                let datasets = self.session.report.data.as_ref().map(|d| d.datasets.clone()).unwrap_or_default();
                let status = self.status.clone();
                if self.run("report.setData", json!({"connection": name, "query": query, "datasets": datasets})).is_some() {
                    self.status = status;
                }
            }
        }
    }

    /// Saves the report to `path`.
    pub fn save_report(&mut self, path: &Path) {
        let Some(report) = self.run("report.get", json!({})) else { return };
        let text = match serde_json::to_string_pretty(&report) {
            Ok(t) => t,
            Err(e) => {
                self.status = e.to_string();
                return;
            }
        };
        match std::fs::write(path, text) {
            Ok(()) => {
                self.path = Some(path.to_owned());
                self.status = tf!("saved {file}", file = path.display());
            }
            Err(e) => self.status = format!("{}: {e}", path.display()),
        }
    }

    /// Exports the report as `format` (`pdf`, `html`, `xlsx`, `docx`) to `path`; the PDF, HTML
    /// and Word files keep the pages set with [`Self::set_export_pages`], and a sheet of labels
    /// starts after the labels set with [`Self::set_export_skip_labels`].
    pub fn export(&mut self, format: &str, path: &Path) {
        let mut params = json!({"format": format});
        let pages = self.export_pages.trim();
        // An Excel sheet is continuous: it has no pages to pick from, nor labels to skip.
        if !pages.is_empty() && format != "xlsx" {
            params["pages"] = json!(pages);
        }
        if self.export_skip_labels > 0 && self.is_label_sheet() && format != "xlsx" {
            params["skipLabels"] = json!(self.export_skip_labels);
        }
        self.export_with(params, path);
    }

    /// Exports an HTML page whose clicks on charts, cross-tab headings and slicers filter the
    /// report, the bookmarks as buttons, every page, from the viewer's filters, to `path`.
    pub fn export_interactive(&mut self, path: &Path) {
        self.export_with(json!({"format": "html", "interactive": true}), path);
    }

    /// The pages the next PDF, HTML and Word exports keep ("1-3,5", "8-"); empty for all.
    pub fn set_export_pages(&mut self, pages: &str) {
        pages.clone_into(&mut self.export_pages);
    }

    /// The label positions the next PDF, HTML and Word exports of a sheet of labels leave empty.
    pub fn set_export_skip_labels(&mut self, n: u32) {
        self.export_skip_labels = n;
    }

    /// Whether the report prints in columns, as a sheet of labels does.
    fn is_label_sheet(&self) -> bool {
        self.session.report.page.columns > 1
    }

    /// Exports the report's detail rows alone, as an Excel table (`xlsx`) or CSV (`csv`), to `path`.
    pub fn export_rows(&mut self, format: &str, path: &Path) {
        self.export_as(format, true, path);
    }

    /// Exports the report's detail rows as CSV with `separator` (`,`, `;`, `tab` or `|`) to `path`.
    pub fn export_csv(&mut self, separator: &str, path: &Path) {
        self.export_with(json!({"format": "csv", "dataOnly": true, "separator": separator}), path);
    }

    fn export_as(&mut self, format: &str, data_only: bool, path: &Path) {
        self.export_with(json!({"format": format, "dataOnly": data_only}), path);
    }

    /// Renders with `params` (and the report's parameter values) and writes the file to `path`.
    fn export_with(&mut self, mut params: Json, path: &Path) {
        let format = params["format"].as_str().unwrap_or("html").to_owned();
        let format = format.as_str();
        params["params"] = json!(self.param_values);
        let Some(r) = self.run("report.render", params) else { return };
        let bytes = match format {
            "html" | "csv" => r[format].as_str().map(|h| h.as_bytes().to_vec()),
            _ => r[format!("{format}Base64")].as_str().and_then(reportcraft_engine::base64::decode),
        };
        let Some(bytes) = bytes else {
            self.status = format!("the engine gave no {format} file");
            return;
        };
        match std::fs::write(path, bytes) {
            Ok(()) => {
                let warnings: Vec<&str> = r["warnings"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
                self.status = if warnings.is_empty() {
                    format!("exported {}", path.display())
                } else {
                    format!("exported {} ({})", path.display(), warnings.join("; "))
                };
            }
            Err(e) => self.status = format!("{}: {e}", path.display()),
        }
    }

    /// A click on a chart's bar or a cross-tab's heading filters the preview on it: alone, or
    /// added to the field's other values with `add` (Ctrl); clicking the only value kept again
    /// removes the filter, as clicking a selected value again does in a dashboard.
    pub(crate) fn toggle_filter(&mut self, pick: &reportcraft_layout::Pick, add: bool) {
        let current: Vec<String> =
            self.session.filters.iter().find(|f| f.field.eq_ignore_ascii_case(&pick.field)).map(|f| f.values.clone()).unwrap_or_default();
        let values: Vec<String> = match (add, current.contains(&pick.value)) {
            (true, true) => current.into_iter().filter(|v| *v != pick.value).collect(),
            (true, false) => current.into_iter().chain(std::iter::once(pick.value.clone())).collect(),
            (false, true) if current.len() == 1 => Vec::new(),
            (false, _) => vec![pick.value.clone()],
        };
        self.run("view.setFilter", json!({"field": pick.field, "values": values}));
    }

    /// A click in the preview: a drop-down or range slicer opens its choices, anything else
    /// filters on what it stands for (`toggle_filter`).
    pub(crate) fn picked(&mut self, pick: reportcraft_layout::Pick, add: bool, at: Option<egui::Pos2>) {
        match pick.choices {
            Some(choices) => self.chooser = Some(chooser::Chooser { field: pick.field, choices, at, span: None }),
            None => self.toggle_filter(&pick, add),
        }
    }

    /// The open slicer's choices; a change filters the report.
    fn chooser_window(&mut self, ui: &mut egui::Ui) {
        let Some(open) = self.chooser.as_mut() else { return };
        let current = self.session.filters.iter().find(|f| f.field.eq_ignore_ascii_case(&open.field));
        let (set, still_open) = chooser::window(ui.ctx(), open, current);
        if let Some(params) = set {
            self.run("view.setFilter", params);
        }
        if !still_open {
            self.chooser = None;
        }
    }

    /// The viewer's filters above the preview: each with a button that removes it, and one that
    /// clears them all.
    fn filter_bar(&mut self, ui: &mut egui::Ui) {
        let bookmarks: Vec<String> = self.session.report.bookmarks.iter().map(|b| b.name.clone()).collect();
        if self.session.filters.is_empty() && bookmarks.is_empty() {
            return;
        }
        let (mut apply, mut forget) = (None, None);
        if !bookmarks.is_empty() {
            // The report's bookmarks: a click applies one, its menu removes it.
            ui.horizontal_wrapped(|ui| {
                ui.label(tl!("Bookmarks:"));
                for name in &bookmarks {
                    let chip = ui.button(name).on_hover_text(tl!("Apply its filters (right click: remove it)"));
                    if chip.clicked() {
                        apply = Some(name.clone());
                    }
                    chip.context_menu(|ui| {
                        if ui.button(tl!("Remove bookmark")).clicked() {
                            forget = Some(name.clone());
                            ui.close();
                        }
                    });
                }
            });
        }
        let (mut remove, mut clear, mut save) = (None, false, false);
        if !self.session.filters.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(tl!("Filtered:"));
                for f in &self.session.filters {
                    if ui.button(format!("{} = {}  ×", f.field, chooser::filter_text(f))).on_hover_text(tl!("Remove")).clicked() {
                        remove = Some(f.field.clone());
                    }
                }
                clear = ui.button(tl!("Clear filters")).clicked();
                ui.separator();
                ui.add(egui::TextEdit::singleline(&mut self.bookmark_name).hint_text(tl!("bookmark name")).desired_width(140.0));
                let named = reportcraft_model::bookmark_name_is_valid(self.bookmark_name.trim());
                save = ui.add_enabled(named, egui::Button::new(tl!("Save as bookmark"))).clicked();
            });
        }
        if let Some(field) = remove {
            self.run("view.setFilter", json!({"field": field, "values": []}));
        }
        if clear {
            self.run("view.clearFilters", json!({}));
        }
        if let Some(name) = apply {
            self.run("view.applyBookmark", json!({"name": name}));
        }
        if let Some(name) = forget {
            self.run("view.removeBookmark", json!({"name": name}));
        }
        if save {
            self.save_bookmark();
        }
    }

    /// Saves the viewer's filters in the report under the name typed in the filter bar.
    fn save_bookmark(&mut self) {
        let name = std::mem::take(&mut self.bookmark_name);
        if self.run("view.saveBookmark", json!({"name": name.trim()})).is_none() {
            self.bookmark_name = name;
        }
    }

    fn refresh_preview(&mut self) {
        if self.preview.revision == Some(self.revision) {
            return;
        }
        self.preview.revision = Some(self.revision);
        match self.session.execute("report.render", &json!({"format": "json", "params": self.param_values})) {
            Ok(v) => match serde_json::from_value::<Document>(v) {
                Ok(doc) => {
                    self.preview.document = Some(doc);
                    self.preview.error = None;
                }
                Err(e) => self.preview.error = Some(e.to_string()),
            },
            Err(e) => self.preview.error = Some(e.to_string()),
        }
    }

    /// One frame of the designer window.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("menu").show(ui, |ui| self.menu(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui));
        let mut picked = None;
        egui::Panel::right("preview").resizable(true).default_size(420.0).show(ui, |ui| {
            ui.heading(tl!("Preview"));
            self.filter_bar(ui);
            self.refresh_preview();
            match (&self.preview.document, &self.preview.error) {
                (_, Some(e)) => {
                    ui.colored_label(egui::Color32::from_rgb(0xcc, 0, 0), e);
                }
                (Some(doc), None) => {
                    // What the layout noticed (a barcode too fine to print), above the pages.
                    for w in &doc.warnings {
                        ui.colored_label(egui::Color32::from_rgb(0xb3, 0x6b, 0), format!("⚠ {w}"));
                    }
                    if let Some((pick, add)) = preview::show(ui, doc) {
                        picked = Some((pick, add));
                    }
                }
                (None, None) => {}
            }
        });
        if let Some((pick, add)) = picked {
            let at = ui.ctx().pointer_latest_pos();
            self.picked(pick, add, at);
        }
        egui::Panel::bottom("properties").resizable(true).default_size(190.0).show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.properties(ui));
        });
        egui::Panel::left("fields").resizable(true).default_size(170.0).show(ui, |ui| self.fields(ui));
        // Delete removes the selected element, and Ctrl+Z / Ctrl+Shift+Z (or Ctrl+Y) undo and redo,
        // unless a text box has the keyboard (it undoes its own typing).
        if !ui.ctx().egui_wants_keyboard_input() {
            if ui.input(|i| i.key_pressed(egui::Key::Delete)) {
                self.delete_selected();
            }
            self.clipboard_keys(ui);
            self.nudge_keys(ui);
            if ui.input_mut(|i| i.consume_shortcut(&REDO) || i.consume_shortcut(&REDO_Y)) {
                self.redo();
            } else if ui.input_mut(|i| i.consume_shortcut(&UNDO)) {
                self.undo();
            }
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(self.session.report.title.clone());
                ui.add(egui::Slider::new(&mut self.zoom, 1.0..=5.0).text(tl!("zoom")));
                // A page fitted to its content: the size the preview gave it.
                if let Some(size) = self.fitted_size() {
                    ui.label(size).on_hover_text(tl!("The page is fitted to its content: this is its size in the preview."));
                }
            });
            let selection = self.selection();
            let events = canvas::show(ui, &self.session.report, self.zoom, canvas::Selection { items: &selection }, &mut self.canvas);
            for e in events {
                self.apply(e);
            }
        });
        self.saved_query_window(ui);
        self.structure_window(ui);
        self.print_window(ui);
        self.connections_window(ui);
        self.chooser_window(ui);
    }

    /// The size of a page fitted to its content, as the preview laid it out (`page 297 × 187 mm`).
    pub(crate) fn fitted_size(&self) -> Option<String> {
        let doc = self.preview.document.as_ref().filter(|_| self.session.report.page.fit_to_content)?;
        Some(format!("{} {:.0} × {:.0} mm", tl!("page"), doc.width_mm, doc.height_mm))
    }

    fn open_print(&mut self) {
        let printers = self
            .run("file.printers", json!({}))
            .map(|r| r["printers"].as_array().into_iter().flatten().filter_map(|p| p["name"].as_str().map(str::to_owned)).collect());
        self.print = Some(forms::Print::new(printers.unwrap_or_default()));
    }

    fn print_window(&mut self, ui: &mut egui::Ui) {
        let Some(form) = self.print.as_mut() else { return };
        let ask = forms::print(ui.ctx(), form);
        let (confirm, params) = match ask {
            forms::Ask::Nothing => return,
            forms::Ask::Close => {
                self.print = None;
                return;
            }
            forms::Ask::Check => (false, form.params(false, &self.param_values)),
            forms::Ask::Go => (true, form.params(true, &self.param_values)),
        };
        // The person clicked: the window's session prints (a person's policy).
        if let Some(r) = self.run("file.print", params) {
            let command: Vec<&str> = r["command"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
            let summary = tf!("{n} page(s) of {of}, {copies} copy(ies)", n = r["pages"], of = r["of"], copies = r["copies"]);
            if let Some(form) = self.print.as_mut() {
                form.job = format!("{summary}\n{}", command.join(" "));
            }
            if confirm {
                self.status = r["spooler"].as_str().map_or_else(|| tl!("sent to the printer").to_owned(), |s| s.trim().to_owned());
                self.print = None;
            }
        }
    }

    fn connection_list(&mut self) -> Vec<(String, String, String)> {
        self.run("data.connections", json!({}))
            .map(|r| {
                r["connections"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| {
                        let s = |k: &str| c[k].as_str().unwrap_or_default().to_owned();
                        (s("name"), s("kind"), s("target"))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn open_connections(&mut self) {
        let list = self.connection_list();
        self.connections = Some(forms::Connections::new(list));
    }

    fn connections_window(&mut self, ui: &mut egui::Ui) {
        let Some(form) = self.connections.as_mut() else { return };
        match forms::connections(ui.ctx(), form) {
            forms::Manage::Nothing => {}
            forms::Manage::Close => self.connections = None,
            forms::Manage::Browse => {
                if let Some(p) = self.dialogs.open(tl!("Database file"), &["db", "sqlite", "sqlite3"])
                    && let Some(form) = self.connections.as_mut()
                {
                    form.path = p.display().to_string();
                }
            }
            forms::Manage::Save => {
                let params = form.params();
                if self.run("data.saveConnection", params).is_some() {
                    self.status = tl!("connection saved").to_owned();
                    let list = self.connection_list();
                    if let Some(form) = self.connections.as_mut() {
                        form.list = list;
                        form.password.clear();
                    }
                }
            }
            forms::Manage::Test(name) => {
                if let Some(r) = self.run("data.testConnection", json!({"name": name})) {
                    self.status = tf!("{name}: works, {n} table(s)", name = name, n = r["tables"]);
                }
            }
            forms::Manage::Delete(name) => {
                if self.run("data.deleteConnection", json!({"name": name, "confirm": true})).is_some() {
                    let list = self.connection_list();
                    if let Some(form) = self.connections.as_mut() {
                        form.list = list;
                    }
                }
            }
        }
    }

    fn structure_window(&mut self, ui: &mut egui::Ui) {
        let fields = self.field_names();
        let Some(draft) = self.structure.as_mut() else { return };
        match structure::show(ui.ctx(), draft, &fields) {
            structure::Outcome::Open => {}
            structure::Outcome::Close => self.structure = None,
            structure::Outcome::Apply => {
                let params = draft.params();
                if self.run("report.setStructure", params).is_some() {
                    self.structure = None;
                    self.status = tl!("structure applied").to_owned();
                }
            }
        }
    }

    /// Runs `report.validate` and puts its findings in the status line.
    pub fn check(&mut self) {
        let Some(r) = self.run("report.validate", json!({})) else { return };
        let found: Vec<String> = r["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| format!("{}: {}", d["location"].as_str().unwrap_or(""), d["message"].as_str().unwrap_or("")))
            .collect();
        self.status = if found.is_empty() { tl!("no problem found").to_owned() } else { found.join(" · ") };
    }

    fn menu(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(tl!("File"), |ui| {
                if ui.button(tl!("New report")).clicked() {
                    self.run("file.new", json!({}));
                    self.path = None;
                    self.selected = None;
                }
                if ui.button(tl!("Open sample")).clicked() {
                    self.open_sample("rentals");
                }
                if ui.button(tl!("Open report…")).clicked()
                    && let Some(p) = self.dialogs.open("Open report", &["json"])
                {
                    self.open_report(&p);
                }
                if ui.button(tl!("Import QWeb template…")).on_hover_text(tl!("a report template from Odoo, in XML")).clicked()
                    && let Some(p) = self.dialogs.open(tl!("Import QWeb template…").trim_end_matches('…'), &["xml"])
                {
                    self.import_qweb(&p);
                }
                if ui.button(tl!("Save report…")).clicked() {
                    let name = self
                        .path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .map_or_else(|| "report.rcr.json".to_owned(), |n| n.to_string_lossy().into_owned());
                    if let Some(p) = self.dialogs.save("Save report", "json", &name) {
                        self.save_report(&p);
                    }
                }
                if ui.button(tl!("Print…")).clicked() {
                    self.open_print();
                }
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(tl!("Pages"));
                    ui.add(egui::TextEdit::singleline(&mut self.export_pages).hint_text(tl!("all, or 1-3,5")).desired_width(90.0))
                        .on_hover_text(tl!("the pages the PDF, HTML and DOCX exports keep"));
                });
                if self.is_label_sheet() {
                    ui.horizontal(|ui| {
                        ui.label(tl!("Labels already used"))
                            .on_hover_text(tl!("on a partly used sheet of labels: the first label goes into the next position"));
                        ui.add(egui::DragValue::new(&mut self.export_skip_labels).range(0..=999));
                    });
                }
                for (label, format) in [("Export PDF…", "pdf"), ("Export HTML…", "html"), ("Export DOCX…", "docx"), ("Export XLSX…", "xlsx")]
                {
                    if ui.button(tl!(label)).clicked()
                        && let Some(p) = self.dialogs.save(tl!(label).trim_end_matches('…'), format, &format!("report.{format}"))
                    {
                        self.export(format, &p);
                    }
                    if format == "html"
                        && ui
                            .button(tl!("Export interactive HTML…"))
                            .on_hover_text(tl!(
                                "a page whose charts, cross-tab headings and filter controls filter it on a click, with the report's bookmarks"
                            ))
                            .clicked()
                        && let Some(p) = self.dialogs.save(tl!("Export interactive HTML…").trim_end_matches('…'), "html", "report.html")
                    {
                        self.export_interactive(&p);
                    }
                }
                if ui
                    .button(tl!("Export XLSX (data only)…"))
                    .on_hover_text(tl!("the detail rows as a table with a header row, to analyse in a spreadsheet"))
                    .clicked()
                    && let Some(p) = self.dialogs.save(tl!("Export XLSX (data only)…").trim_end_matches('…'), "xlsx", "rows.xlsx")
                {
                    self.export_rows("xlsx", &p);
                }
                ui.menu_button(tl!("Export CSV (data only)"), |ui| {
                    // A semicolon is what Excel reads in languages that write decimals with a comma.
                    for (label, separator) in CSV_SEPARATORS {
                        if ui.button(tl!(label)).on_hover_text(tl!("the detail rows as CSV, values unformatted, for other tools")).clicked()
                            && let Some(p) = self.dialogs.save(tl!("Export CSV (data only)"), "csv", "rows.csv")
                        {
                            self.export_csv(separator, &p);
                        }
                    }
                });
            });
            ui.menu_button(tl!("Edit"), |ui| {
                let (undo, redo) = self.menu_steps();
                if ui
                    .add_enabled(
                        undo.is_some(),
                        egui::Button::new(undo.unwrap_or_else(|| tl!("Undo").to_owned())).shortcut_text(ui.ctx().format_shortcut(&UNDO)),
                    )
                    .clicked()
                {
                    self.undo();
                }
                if ui
                    .add_enabled(
                        redo.is_some(),
                        egui::Button::new(redo.unwrap_or_else(|| tl!("Redo").to_owned())).shortcut_text(ui.ctx().format_shortcut(&REDO)),
                    )
                    .clicked()
                {
                    self.redo();
                }
                ui.separator();
                let selected = self.selected.is_some();
                let item = |ui: &mut egui::Ui, enabled: bool, label: &str, keys: &egui::KeyboardShortcut| {
                    ui.add_enabled(enabled, egui::Button::new(tl!(label)).shortcut_text(ui.ctx().format_shortcut(keys))).clicked()
                };
                if item(ui, selected, "Cut", &CUT)
                    && let Some(text) = self.cut_selected()
                {
                    ui.ctx().copy_text(text);
                }
                if item(ui, selected, "Copy", &COPY)
                    && let Some(text) = self.copy_selected()
                {
                    ui.ctx().copy_text(text);
                }
                if item(ui, self.clipboard.is_some(), "Paste", &PASTE) {
                    self.paste(None);
                }
                if item(ui, selected, "Duplicate", &DUPLICATE) {
                    self.duplicate_selected();
                }
                let delete = if self.selection().len() > 1 { tl!("Delete elements") } else { tl!("Delete element") };
                if ui.add_enabled(selected, egui::Button::new(delete)).clicked() {
                    self.delete_selected();
                }
                ui.separator();
                self.arrange_menus(ui);
            });
            ui.menu_button(tl!("Insert"), |ui| {
                for kind in
                    ["Text", "Field", "Formula", "Total", "Page number", "Line", "Box", "Chart", "KPI tile", "Filter control", "Cross-tab", "Barcode"]
                {
                    if ui.button(tl!(kind)).clicked() {
                        self.insert(kind);
                    }
                }
            });
            ui.menu_button(tl!("Report"), |ui| {
                if ui.button(tl!("Groups, sort, formulas and parameters…")).clicked() {
                    self.structure = Some(structure::Draft::of(&self.session.report));
                }
                if ui.button(tl!("Check the report")).clicked() {
                    self.check();
                }
            });
            ui.menu_button(tl!("View"), |ui| {
                ui.menu_button(tl!("Language"), |ui| {
                    let current = i18n::language();
                    let saved = self.saved_language.clone();
                    if ui.selectable_label(saved.is_none(), tl!("The system's language")).clicked() {
                        self.choose_language(None);
                    }
                    for (code, name) in i18n::languages() {
                        if ui.selectable_label(saved.is_some() && code == current, name).clicked() {
                            self.choose_language(Some(&code));
                        }
                    }
                    if i18n::languages().len() == 1 {
                        ui.label(tl!("Other languages come with the craft-i18n catalogs (CRAFT_I18N_DIR at build time)."));
                    }
                });
            });
            ui.menu_button(tl!("Data"), |ui| {
                if ui.button(tl!("Load CSV…")).clicked()
                    && let Some(p) = self.dialogs.open("Load CSV", &["csv", "txt"])
                {
                    self.load_csv(&p);
                }
                let bound = self.session.report.data.is_some();
                if ui.add_enabled(bound, egui::Button::new(tl!("Reload the report's data"))).clicked() {
                    self.load_report_data();
                }
                if ui.button(tl!("Load from a saved connection…")).clicked() {
                    self.saved_query = Some(SavedQuery::of(&self.session.report));
                }
                if ui.button(tl!("Connections…")).clicked() {
                    self.open_connections();
                }
            });
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let file = self.path.as_ref().map_or_else(|| tl!("unsaved report").to_owned(), |p| p.display().to_string());
            ui.label(file);
            ui.separator();
            ui.label(if self.data.is_empty() { tl!("no data") } else { &self.data });
            ui.separator();
            // Shortened to the window's width (hover shows it all), so it never squeezes the panels.
            ui.add(egui::Label::new(&self.status).truncate());
        });
    }

    /// The fields a report can show: the data's columns, its subreports' results and the named
    /// formulas.
    fn field_names(&self) -> Vec<String> {
        let report = &self.session.report;
        let columns = self.session.rows.columns.iter().map(|c| c.name.clone());
        columns.chain(report.subreport_results().into_iter().map(|r| r.name.clone())).chain(report.formulas.iter().map(|f| f.name.clone())).collect()
    }

    /// The field list: drag a field or a parameter onto a band.
    fn fields(&mut self, ui: &mut egui::Ui) {
        ui.heading(tl!("Fields"));
        if self.session.rows.columns.is_empty() {
            ui.label(tl!("Load data (Data menu) to list its fields."));
        }
        let drag = |ui: &mut egui::Ui, key: &str, text: String, what: canvas::FieldDrop| {
            ui.dnd_drag_source(ui.make_persistent_id(("field", key)), what, |ui| {
                ui.label(text);
            });
        };
        for c in &self.session.rows.columns {
            let kind = match c.field_type {
                reportcraft_core::FieldType::Text => tl!("text"),
                reportcraft_core::FieldType::Integer => tl!("integer"),
                reportcraft_core::FieldType::Number => tl!("number"),
                reportcraft_core::FieldType::Bool => tl!("yes/no"),
            };
            drag(ui, &c.name, format!("{}  ·  {kind}", c.name), canvas::FieldDrop::Field(c.name.clone()));
        }
        let results = self.session.report.subreport_results();
        if !results.is_empty() {
            ui.separator();
            ui.label(tl!("Subreport results"));
            for r in results {
                let text = format!("{} = {}([{}])", r.name, canvas::aggregate_name(r.function), r.field);
                drag(ui, &r.name, text, canvas::FieldDrop::Field(r.name.clone()));
            }
        }
        if !self.session.report.formulas.is_empty() {
            ui.separator();
            ui.label(tl!("Formulas"));
            for f in &self.session.report.formulas {
                drag(ui, &f.name, format!("{} = {}", f.name, f.expression), canvas::FieldDrop::Field(f.name.clone()));
            }
        }
        if !self.session.report.parameters.is_empty() {
            ui.separator();
            ui.label(tl!("Parameters"));
            let mut changed = false;
            for p in &self.session.report.parameters {
                drag(
                    ui,
                    &format!("param:{}", p.name),
                    if p.label.is_empty() { p.name.clone() } else { p.label.clone() },
                    canvas::FieldDrop::Parameter(p.name.clone()),
                );
                let value = self.param_values.entry(p.name.clone()).or_default();
                let hint = p.default.clone().unwrap_or_else(|| match p.kind {
                    reportcraft_model::ParamType::Date => "YYYY-MM-DD".into(),
                    reportcraft_model::ParamType::DateRange => "YYYY-MM-DD..YYYY-MM-DD".into(),
                    _ => String::new(),
                });
                changed |= props::finished(&ui.add(egui::TextEdit::singleline(value).hint_text(hint)));
            }
            // An empty box means no value given (the default applies).
            self.param_values.retain(|_, v| !v.trim().is_empty());
            if changed {
                self.revision += 1;
            }
        }
    }

    /// Turns what happened on the canvas into commands.
    fn apply(&mut self, event: canvas::Event) {
        match event {
            canvas::Event::Select { band, index, add: false } => self.select(vec![(band, index)]),
            canvas::Event::Select { band, index, add: true } => {
                let mut items = self.selection();
                match items.iter().position(|(b, i)| *b == band && *i == index) {
                    Some(at) => {
                        items.remove(at);
                    }
                    None => items.push((band, index)),
                }
                self.select(items);
            }
            canvas::Event::SelectMany { items, add } => {
                let mut all = if add { self.selection() } else { Vec::new() };
                for item in items {
                    if !all.contains(&item) {
                        all.push(item);
                    }
                }
                self.select(all);
            }
            canvas::Event::ClearSelection => {
                self.select(Vec::new());
            }
            canvas::Event::MoveMany { dx_mm, dy_mm } => self.move_selection(dx_mm, dy_mm, "Move elements"),
            canvas::Event::SelectBand(band) => {
                self.select(Vec::new());
                self.selected_band = Some(band);
            }
            canvas::Event::Move { band, index, to, x_mm, y_mm } => {
                let Some(mut el) = self.element(&band, index) else { return };
                el.x_mm = x_mm;
                el.y_mm = y_mm;
                let mut params = json!({"band": band, "index": index, "element": el});
                if to != band {
                    params["move_to"] = json!(to);
                }
                if let Some(r) = self.run_as("report.setElement", params, Some("Move element")) {
                    let index = r["index"].as_u64().and_then(|i| usize::try_from(i).ok()).unwrap_or(index);
                    self.selected = Some((r["band"].as_str().unwrap_or(&band).to_owned(), index));
                }
            }
            canvas::Event::Resize { band, index, width_mm, height_mm } => {
                let Some(mut el) = self.element(&band, index) else { return };
                el.width_mm = width_mm;
                el.height_mm = height_mm;
                self.run_as("report.setElement", json!({"band": band, "index": index, "element": el}), Some("Resize element"));
            }
            canvas::Event::BandHeight { band, height_mm } => {
                if self.run_as("report.setBand", json!({"band": band, "height_mm": height_mm}), Some("Resize band")).is_some() {
                    self.selected = None;
                    self.selected_band = Some(band);
                }
            }
            canvas::Event::Drop { band, x_mm, y_mm, what } => {
                let el = what.element(x_mm, y_mm);
                if let Some(r) = self.run("report.addElement", json!({"band": band, "element": el})) {
                    let index = r["index"].as_u64().and_then(|i| usize::try_from(i).ok()).unwrap_or(0);
                    self.selected = Some((band, index));
                    self.selected_band = None;
                }
            }
        }
    }

    fn element(&self, band: &str, index: usize) -> Option<reportcraft_model::Element> {
        self.session.report.bands().into_iter().find(|(n, _)| n == band).and_then(|(_, b)| b.elements.get(index).cloned())
    }

    /// Asks for a picture file and reads it; `None` (with the reason in the status line) when
    /// none was chosen or it isn't a PNG, JPEG, WebP or GIF picture within the limits.
    fn choose_picture(&mut self) -> Option<reportcraft_model::ImageData> {
        let path = self.dialogs.open(tl!("Choose a picture"), &["png", "jpg", "jpeg", "webp", "gif"])?;
        let too_large = || reportcraft_core::image::PictureError::TooLarge.to_string();
        let read = std::fs::metadata(&path)
            .map_err(|e| e.to_string())
            .and_then(|m| if m.len() > reportcraft_core::limits::MAX_IMAGE_BYTES as u64 { Err(too_large()) } else { Ok(()) })
            .and_then(|()| std::fs::read(&path).map_err(|e| e.to_string()))
            .and_then(|bytes| reportcraft_core::image::Picture::read(&bytes).map_err(|e| e.to_string()));
        match read {
            Ok(p) => Some(p.data),
            Err(e) => {
                self.status = format!("{}: {e}", path.display());
                None
            }
        }
    }

    /// Embeds a chosen picture in the selected image element.
    fn embed_picture(&mut self) {
        let Some((band, index)) = self.selected.clone() else { return };
        let Some(mut el) = self.element(&band, index) else { return };
        if !matches!(el.content, reportcraft_model::Content::Image { .. }) {
            return;
        }
        let Some(data) = self.choose_picture() else { return };
        if let reportcraft_model::Content::Image { data: slot, field, .. } = &mut el.content {
            *slot = Some(data);
            *field = None;
        }
        self.run_as("report.setElement", json!({"band": band, "index": index, "element": el}), Some("Change picture"));
    }

    /// Adds an element of `kind` to the selected band (the detail band when none is).
    pub fn insert(&mut self, kind: &str) {
        let band = self.selected.as_ref().map(|(b, _)| b.clone()).or_else(|| self.selected_band.clone()).unwrap_or_else(|| "detail".to_owned());
        let first = self.field_names().first().cloned().unwrap_or_default();
        let mut el = canvas::FieldDrop::Field(first.clone()).element(0.0, 0.0);
        el.content = props::content_of(kind, &reportcraft_model::Content::Text { text: kind.to_owned() }, &first);
        if matches!(el.content, reportcraft_model::Content::Line { .. }) {
            el.height_mm = 0.0;
        }
        if matches!(el.content, reportcraft_model::Content::Chart { .. } | reportcraft_model::Content::Crosstab { .. }) {
            (el.width_mm, el.height_mm) = (120.0, 50.0);
        }
        // A cross-tab shows every line, as tables do; unticked, it fits its box (a dashboard's).
        el.can_grow = matches!(el.content, reportcraft_model::Content::Crosstab { .. });
        if matches!(el.content, reportcraft_model::Content::Barcode { .. }) {
            (el.width_mm, el.height_mm) = (50.0, 15.0);
        }
        // A tile or chart totals a number: the first numeric column, or a count when there is none.
        let numeric = self
            .session
            .rows
            .columns
            .iter()
            .find(|c| matches!(c.field_type, reportcraft_core::FieldType::Integer | reportcraft_core::FieldType::Number));
        match (&mut el.content, numeric) {
            (reportcraft_model::Content::Kpi { value, .. } | reportcraft_model::Content::Chart { value, .. }, Some(c)) => *value = c.name.clone(),
            (reportcraft_model::Content::Kpi { function, .. } | reportcraft_model::Content::Chart { function, .. }, None) => {
                *function = reportcraft_model::AggregateFn::Count
            }
            _ => {}
        }
        if matches!(el.content, reportcraft_model::Content::Kpi { .. }) {
            (el.width_mm, el.height_mm) = (55.0, 25.0);
        }
        if matches!(el.content, reportcraft_model::Content::Slicer { .. }) {
            (el.width_mm, el.height_mm) = (45.0, 50.0);
        }
        if let reportcraft_model::Content::Image { data, field, .. } = &mut el.content {
            // A picture file first; with none chosen, the picture comes from the first field.
            (el.width_mm, el.height_mm) = (40.0, 20.0);
            if let Some(chosen) = self.choose_picture() {
                *data = Some(chosen);
                *field = None;
            }
        }
        if let Some(r) = self.run("report.addElement", json!({"band": band, "element": el})) {
            let index = r["index"].as_u64().and_then(|i| usize::try_from(i).ok()).unwrap_or(0);
            self.selected = Some((band, index));
            self.selected_band = None;
        }
    }

    /// The Edit menu's entries, "Undo Move element" and "Redo Add element", when there is an
    /// edit to undo or redo.
    pub fn menu_steps(&self) -> (Option<String>, Option<String>) {
        let (undo, redo) = self.session.step_names();
        (undo.map(|s| tf!("Undo {step}", step = tl!(s))), redo.map(|s| tf!("Redo {step}", step = tl!(s))))
    }

    /// Puts back the report as it was before the last change.
    pub fn undo(&mut self) {
        if let Some(r) = self.run("edit.undo", json!({})) {
            self.status = tf!("undone: {step}", step = tl!(r["step"].as_str().unwrap_or_default()));
        }
    }

    /// Does again what was undone.
    pub fn redo(&mut self) {
        if let Some(r) = self.run("edit.redo", json!({})) {
            self.status = tf!("redone: {step}", step = tl!(r["step"].as_str().unwrap_or_default()));
        }
    }

    /// Cut, copy and paste as the window hands them over (the system's shortcuts), and Ctrl+D.
    fn clipboard_keys(&mut self, ui: &mut egui::Ui) {
        let events: Vec<egui::Event> =
            ui.input(|i| i.events.iter().filter(|e| matches!(e, egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_))).cloned().collect());
        for event in events {
            let copied = match event {
                egui::Event::Copy => self.copy_selected(),
                egui::Event::Cut => self.cut_selected(),
                egui::Event::Paste(text) => {
                    self.paste(Some(&text));
                    None
                }
                _ => None,
            };
            if let Some(text) = copied {
                ui.ctx().copy_text(text);
            }
        }
        if ui.input_mut(|i| i.consume_shortcut(&DUPLICATE)) {
            self.duplicate_selected();
        }
    }

    /// Switches the interface to `code` (`None`: the system's language) and remembers it for the
    /// next start, in the user's settings beside the saved connections.
    pub fn choose_language(&mut self, code: Option<&str>) {
        i18n::set_language(code.unwrap_or("auto"));
        match self.session.save_language(code) {
            Ok(()) => self.saved_language = code.map(str::to_owned),
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Uses the language remembered in the user's settings, if any (the system's otherwise).
    pub fn use_saved_language(&mut self) {
        self.saved_language = self.session.saved_language();
        i18n::set_language(self.saved_language.as_deref().unwrap_or("auto"));
    }

    /// Every selected element, the one the panel edits last; elements that no longer exist are
    /// left out.
    pub(crate) fn selection(&self) -> Vec<(String, usize)> {
        let Some(primary) = self.selected.clone() else { return Vec::new() };
        let more = if self.more_revision == self.revision { self.more_selected.as_slice() } else { &[] };
        let exists = |(band, index): &(String, usize)| self.element(band, *index).is_some();
        let mut out: Vec<(String, usize)> = more.iter().filter(|m| **m != primary && exists(m)).cloned().collect();
        out.push(primary);
        out
    }

    /// Selects these elements (the last one is the panel's), or nothing.
    pub(crate) fn select(&mut self, mut items: Vec<(String, usize)>) {
        self.selected = items.pop();
        self.more_selected = items;
        self.more_revision = self.revision;
        self.selected_band = None;
    }

    /// Moves every selected element by `dx`, `dy` millimetres in its band, on the grid and never
    /// past the band's top or left edge: one step (`report.setElements`) that keeps the selection.
    pub(crate) fn move_selection(&mut self, dx_mm: f64, dy_mm: f64, step: &str) {
        let selection = self.selection();
        let mut changes = Vec::new();
        for (band, index) in &selection {
            let Some(mut el) = self.element(band, *index) else { continue };
            let (x, y) = (canvas::snap(el.x_mm + dx_mm), canvas::snap(el.y_mm + dy_mm));
            if (x - el.x_mm).abs() > 1e-9 || (y - el.y_mm).abs() > 1e-9 {
                el.x_mm = x;
                el.y_mm = y;
                changes.push(json!({"band": band, "index": index, "element": el}));
            }
        }
        if changes.is_empty() {
            return;
        }
        if self.run_as("report.setElements", json!({"elements": changes}), Some(step)).is_some() {
            // The same elements, at the same indexes.
            self.select(selection);
        }
    }

    /// Edit ▸ Align and Edit ▸ Space evenly, for two or three selected elements at least.
    fn arrange_menus(&mut self, ui: &mut egui::Ui) {
        let count = self.selection().len();
        ui.menu_button(tl!("Align"), |ui| {
            for (label, edge) in
                [("Left", "left"), ("Centre", "center"), ("Right", "right"), ("Top", "top"), ("Middle", "middle"), ("Bottom", "bottom")]
            {
                if edge == "top" {
                    ui.separator();
                }
                if ui.add_enabled(count >= 2, egui::Button::new(tl!(label))).clicked() {
                    self.arrange_selection("report.alignElements", ("edge", edge));
                }
            }
        });
        ui.menu_button(tl!("Space evenly"), |ui| {
            for (label, axis) in [("Across", "horizontal"), ("Down", "vertical")] {
                if ui.add_enabled(count >= 3, egui::Button::new(tl!(label))).clicked() {
                    self.arrange_selection("report.distributeElements", ("axis", axis));
                }
            }
        });
    }

    /// Lines up (`report.alignElements`) or spaces out (`report.distributeElements`) every selected
    /// element: one step that keeps the selection.
    pub(crate) fn arrange_selection(&mut self, command: &str, (key, value): (&str, &str)) {
        let selection = self.selection();
        let mut params = serde_json::Map::new();
        params.insert("elements".into(), selection.iter().map(|(band, index)| json!({"band": band, "index": index})).collect());
        params.insert(key.into(), Json::from(value));
        if self.run(command, Json::Object(params)).is_some() {
            // The same elements, at the same indexes.
            self.select(selection);
        }
    }

    /// Deletes the selected elements (one step).
    pub fn delete_selected(&mut self) {
        self.remove_selected(None);
    }

    /// Removes the selected elements in one undo step, named `step` or after the command; `false`
    /// when nothing went.
    fn remove_selected(&mut self, step: Option<&str>) -> bool {
        let items: Vec<Json> = self.selection().iter().map(|(band, index)| json!({"band": band, "index": index})).collect();
        let removed = match items.as_slice() {
            [] => None,
            [one] => self.run_as("report.removeElement", one.clone(), step),
            _ => self.run_as("report.removeElements", json!({"elements": items}), step),
        };
        if removed.is_some() {
            self.select(Vec::new());
        }
        removed.is_some()
    }

    /// The working copy for what is selected, taken again after every change to the session.
    fn sync_draft(&mut self) {
        let wanted = match (&self.selected, &self.selected_band, &self.draft) {
            (Some((b, i)), _, Some((rev, Draft::Element(db, di, _)))) => *rev != self.revision || b != db || i != di,
            (None, Some(b), Some((rev, Draft::Band(db, _)))) => *rev != self.revision || b != db,
            (None, None, Some((rev, Draft::Report(_)))) => *rev != self.revision,
            _ => true,
        };
        if !wanted {
            return;
        }
        let r = &self.session.report;
        let draft = match (&self.selected, &self.selected_band) {
            (Some((b, i)), _) => self.element(b, *i).map(|el| Draft::Element(b.clone(), *i, Box::new(el))),
            (None, Some(b)) => r.bands().into_iter().find(|(n, _)| n == b).map(|(_, band)| Draft::Band(b.clone(), band.clone())),
            (None, None) => Some(Draft::Report(props::ReportDraft {
                title: r.title.clone(),
                locale: r.locale.clone(),
                paper: r.page.paper.map_or_else(|| "custom".to_owned(), |p| format!("{p:?}")),
                landscape: r.page.orientation == reportcraft_model::Orientation::Landscape,
                margin_mm: r.page.margin_mm,
                fit_to_content: r.page.fit_to_content,
            })),
        };
        if draft.is_none() {
            self.selected = None;
            self.selected_band = None;
        }
        self.draft = draft.map(|d| (self.revision, d));
    }

    /// The properties of what is selected, editable; each finished edit is one command.
    fn properties(&mut self, ui: &mut egui::Ui) {
        self.sync_draft();
        let fields = self.field_names();
        let datasets: Vec<(String, Vec<String>)> =
            self.session.datasets.iter().map(|(name, rows)| (name.clone(), rows.columns.iter().map(|c| c.name.clone()).collect())).collect();
        let selected = self.selection().len();
        let report = &self.session.report;
        let Some((_, draft)) = self.draft.as_mut() else { return };
        let command = match draft {
            Draft::Element(band, index, el) => {
                ui.horizontal(|ui| {
                    ui.heading(tl!("Element"));
                    ui.label(format!("{} · {index}", canvas::band_title(report, band)));
                });
                if selected > 1 {
                    ui.label(tf!("{n} elements selected: they move, copy and delete together; this panel edits the last one clicked.", n = selected));
                }
                props::element(ui, el, &fields, &datasets, &report.locale)
                    .then(|| ("report.setElement", json!({"band": band, "index": index, "element": el})))
            }
            Draft::Band(band, b) => {
                ui.heading(format!("{} · {}", tl!("Band"), canvas::band_title(report, band)));
                props::band(ui, b, band).then(|| {
                    let formula = |f: &Option<String>| f.clone().unwrap_or_default();
                    (
                        "report.setBand",
                        json!({"band": band, "height_mm": b.height_mm, "visible_if": formula(&b.visible_if), "page_break_before_if": formula(&b.page_break_before_if), "page_break_after_if": formula(&b.page_break_after_if), "rows_per_page": b.rows_per_page, "hide_on_first_page": b.hide_on_first_page, "keep_with_next": b.keep_with_next, "can_shrink": b.can_shrink, "hide_when_blank": b.hide_when_blank, "fill_rows": b.fill_rows}),
                    )
                })
            }
            Draft::Report(r) => {
                ui.heading(tl!("Report"));
                ui.label(tl!("Click an element or a band's name to edit it; drag fields from the list onto a band."));
                props::report(ui, r).then(|| {
                    let mut page = json!({"orientation": if r.landscape { "landscape" } else { "portrait" }, "margin_mm": r.margin_mm, "fit_to_content": r.fit_to_content});
                    if r.paper != "custom" {
                        page["paper"] = json!(r.paper);
                    }
                    ("report.setProperties", json!({"title": r.title, "locale": r.locale, "page": page}))
                })
            }
        };
        if let Some((id, params)) = command
            && self.run(id, params).is_none()
        {
            // Refused (an invalid value): show the report as it is.
            self.draft = None;
        }
        if props::take_picture_request(ui.ctx()) {
            self.embed_picture();
        }
    }

    fn saved_query_window(&mut self, ui: &mut egui::Ui) {
        let Some(form) = self.saved_query.as_mut() else { return };
        let names: Vec<String> = match self.session.execute("data.connections", &json!({})) {
            Ok(r) => r["connections"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str().map(str::to_owned)).collect(),
            Err(_) => Vec::new(),
        };
        let mut open = true;
        let mut load = false;
        egui::Window::new(tl!("Load from a saved connection")).open(&mut open).show(ui.ctx(), |ui| {
            if names.is_empty() {
                ui.label(tl!("No saved connection yet: save one with `reportcraft-cli connections save`."));
                return;
            }
            egui::ComboBox::from_label(tl!("Connection")).selected_text(form.name.clone()).show_ui(ui, |ui| {
                for n in &names {
                    ui.selectable_value(&mut form.name, n.clone(), n);
                }
            });
            ui.label(tl!("Query"));
            ui.add(egui::TextEdit::multiline(&mut form.query).code_editor().desired_rows(4));
            ui.checkbox(&mut form.keep, tl!("Keep in the report (the connection's name and the query)"));
            load = ui.button(tl!("Load")).clicked();
        });
        if load {
            let (name, query, keep) = (form.name.clone(), form.query.clone(), form.keep);
            self.load_saved(&name, &query, keep);
            self.saved_query = None;
        } else if !open {
            self.saved_query = None;
        }
    }
}

#[cfg(test)]
mod tests;
