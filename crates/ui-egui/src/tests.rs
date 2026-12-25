use std::path::PathBuf;

use reportcraft_engine::Session;
use reportcraft_model::{Content, Element};

use crate::{Designer, NoDialogs, canvas, preview};

/// Runs `frames` frames of the designer without a window and returns how many shapes it painted.
fn frames(designer: &mut Designer, frames: usize) -> usize {
    let ctx = egui::Context::default();
    let mut painted = 0;
    for _ in 0..frames {
        let input =
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| designer.ui(ui));
        painted = out.shapes.len();
        // No renderer here to take the font atlas.
        out.textures_delta.clear();
    }
    painted
}

#[test]
fn the_sample_shows_on_the_canvas_and_in_the_preview() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    assert!(d.status().contains("rentals"), "{}", d.status());
    let painted = frames(&mut d, 3);
    assert!(painted > 50, "bands, elements and the preview page: {painted} shapes");
    let doc = d.preview().map(|doc| doc.pages.len());
    assert_eq!(doc, Ok(1));
}

#[test]
fn an_empty_report_and_a_broken_render_still_draw() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    assert!(frames(&mut d, 2) > 0);
    // A required parameter without a value: the preview says why it can't render.
    d.open_sample("rentals");
    let mut report = d.session().report.clone();
    report.parameters.push(reportcraft_model::Parameter { required: true, ..reportcraft_model::Parameter::text("needed", "", None) });
    let json = serde_json::to_string(&report).unwrap_or_default();
    d.run("report.load", serde_json::json!({"json": json}));
    assert!(d.preview().is_err_and(|e| e.contains("needed")));
    assert!(frames(&mut d, 2) > 0);
}

#[test]
fn the_preview_follows_every_change_to_the_session() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let before = d.preview().map(|doc| doc.pages.iter().map(|p| p.items.len()).sum::<usize>()).unwrap_or(0);
    d.run("data.loadCsv", serde_json::json!({"csv": "branch,item,days,amount\nLyon,Scaffold tower,12,540\n"}));
    let after = d.preview().map(|doc| doc.pages.iter().map(|p| p.items.len()).sum::<usize>()).unwrap_or(0);
    assert!(after < before, "{before} items, then {after} with one row");
    // A read-only command doesn't render again.
    let revision = d.revision;
    d.run("report.validate", serde_json::json!({}));
    assert_eq!(d.revision, revision);
}

/// Dialogs that answer with files in a folder.
struct Answers(PathBuf);

impl crate::Dialogs for Answers {
    fn open(&self, _: &str, extensions: &[&str]) -> Option<PathBuf> {
        extensions.first().map(|e| self.0.join(format!("in.{e}")))
    }

    fn save(&self, _: &str, extension: &str, _: &str) -> Option<PathBuf> {
        Some(self.0.join(format!("out.{extension}")))
    }
}

#[test]
fn reports_are_saved_opened_and_exported() {
    let dir = std::env::temp_dir().join(format!("reportcraft-designer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let mut d = Designer::new(Session::default(), Box::new(Answers(dir.clone())));
    d.open_sample("rentals");
    let saved = dir.join("rentals.rcr.json");
    d.save_report(&saved);
    assert!(d.status().starts_with("saved"), "{}", d.status());
    // Another report, then the saved one back (the sample's data stays loaded).
    d.run("report.load", serde_json::json!({"json": serde_json::to_string(&reportcraft_model::Report::new("other")).unwrap_or_default()}));
    assert_eq!(d.session().report.title, "other");
    d.open_report(&saved);
    assert_eq!(d.session().report.title, "Rentals by branch");
    for format in ["html", "xlsx", "docx"] {
        let out = dir.join(format!("r.{format}"));
        d.export(format, &out);
        assert!(std::fs::metadata(&out).is_ok_and(|m| m.len() > 100), "{format}: {}", d.status());
    }
    let rows = dir.join("rows.xlsx");
    d.export_rows("xlsx", &rows);
    assert!(d.status().starts_with("exported"), "{}", d.status());
    let bytes = std::fs::read(&rows).unwrap_or_default();
    assert!(bytes.starts_with(b"PK") && bytes.windows(13).any(|w| w == b"tables/table1"), "an Excel table inside");
    let csv = dir.join("rows.csv");
    d.export_rows("csv", &csv);
    assert!(d.status().starts_with("exported"), "{}", d.status());
    let text = std::fs::read_to_string(&csv).unwrap_or_default();
    assert!(text.lines().count() > 1 && text.ends_with("\r\n"), "a header and rows: {text}");
    d.export_csv(";", &csv);
    let semi = std::fs::read_to_string(&csv).unwrap_or_default();
    assert!(semi.lines().next().is_some_and(|h| h.contains(';') && !h.contains(',')), "a semicolon header: {semi}");
    d.export_csv("tab", &csv);
    assert!(std::fs::read_to_string(&csv).is_ok_and(|t| t.lines().next().is_some_and(|h| h.contains('\t'))), "{}", d.status());
    d.open_report(&dir.join("missing.json"));
    assert!(d.status().contains("missing.json"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_odoo_template_is_imported_and_previewed_on_its_sample_rows() {
    let dir = std::env::temp_dir().join(format!("reportcraft-designer-qweb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let xml = dir.join("invoice.xml");
    let template = r#"<odoo><template id="report_note"><t t-call="web.html_container"><t t-foreach="docs" t-as="o">
        <t t-call="web.external_layout"><h2 t-field="o.name"/><p t-esc="o.total * o.rate()"/>
        <table><tr t-foreach="o.line_ids" t-as="line"><td t-field="line.name"/></tr></table></t></t></t></template></odoo>"#;
    std::fs::write(&xml, template).unwrap_or_default();
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.import_qweb(&xml);
    assert_eq!(d.session().report.title, "report_note");
    assert!(d.status().starts_with("imported"), "{}", d.status());
    assert!(d.status().contains("line 2: expression `o.total * o.rate()`"), "{}", d.status());
    assert_eq!(d.state()["data"].as_str().map(|s| s.ends_with("6 rows")), Some(true), "{}", d.state()["data"]);
    assert!(!d.session().report.page_header.elements.is_empty(), "the letterhead");
    // One step to undo, back to the sample.
    d.undo();
    assert_eq!(d.session().report.title, "Rentals by branch");
    d.import_qweb(&dir.join("missing.xml"));
    assert!(d.status().contains("missing.xml"));
    std::fs::write(&xml, "<odoo>").unwrap_or_default();
    d.import_qweb(&xml);
    assert!(d.status().contains("QWeb"), "{}", d.status());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn elements_are_labelled_by_what_they_show() {
    assert_eq!(canvas::label(&Content::Field { field: "amount".into() }), "[amount]");
    assert_eq!(canvas::label(&Content::Formula { expression: "=[a]*2".into() }), "=[a]*2");
    assert_eq!(canvas::label(&Content::Aggregate { function: reportcraft_model::AggregateFn::Avg, field: "days".into() }), "AVERAGE([days])");
    let mut r = reportcraft_model::Report::new("t");
    r.groups.push(reportcraft_model::Group {
        field: "branch".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        header: Default::default(),
        footer: Default::default(),
        restart_page_numbers: false,
        min_rows: None,
    });
    assert_eq!(canvas::band_title(&r, "groups[0].header"), "Group 1 header (branch)");
    assert_eq!(canvas::band_title(&r, "page_footer"), "Page footer");
}

#[test]
fn the_preview_fits_the_page_to_the_panel() {
    let doc = reportcraft_layout::Document {
        title: "t".into(),
        width_mm: 210.0,
        height_mm: 297.0,
        margin_mm: 15.0,
        pages: Vec::new(),
        warnings: Vec::new(),
        locale: String::new(),
    };
    assert!((preview::scale_for(&doc, 420.0) - 2.0).abs() < 1e-6);
    let flat = reportcraft_layout::Document { width_mm: 0.0, ..doc };
    assert!((preview::scale_for(&flat, 420.0) - 1.0).abs() < 1e-6);
}

#[test]
fn fields_dropped_moved_resized_and_deleted_are_commands() {
    use crate::canvas::{Event, FieldDrop};
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let detail = d.session().report.detail.elements.len();
    d.apply(Event::Drop { band: "detail".into(), x_mm: 150.0, y_mm: 0.5, what: FieldDrop::Field("days".into()) });
    assert_eq!(d.session().report.detail.elements.len(), detail + 1);
    assert_eq!(d.selected, Some(("detail".into(), detail)), "the new element is selected");
    let el = d.session().report.detail.elements.last().cloned().unwrap_or_else(|| FieldDrop::Field(String::new()).element(0.0, 0.0));
    assert_eq!((el.x_mm, &el.content), (150.0, &Content::Field { field: "days".into() }));
    d.apply(Event::Move { band: "detail".into(), index: detail, to: "detail".into(), x_mm: 140.0, y_mm: 1.0 });
    assert_eq!(d.session().report.detail.elements.last().map(|e| (e.x_mm, e.y_mm)), Some((140.0, 1.0)));
    d.apply(Event::Resize { band: "detail".into(), index: detail, width_mm: 20.0, height_mm: 4.5 });
    assert_eq!(d.session().report.detail.elements.last().map(|e| (e.width_mm, e.height_mm)), Some((20.0, 4.5)));
    // Into the report footer: it moves there and stays selected.
    let footer = d.session().report.report_footer.elements.len();
    d.apply(Event::Move { band: "detail".into(), index: detail, to: "report_footer".into(), x_mm: 10.0, y_mm: 0.0 });
    assert_eq!(d.session().report.detail.elements.len(), detail);
    assert_eq!(d.selected, Some(("report_footer".into(), footer)));
    d.delete_selected();
    assert_eq!(d.session().report.report_footer.elements.len(), footer);
    assert!(d.selected.is_none());
    // A move the report can't hold is refused and says why.
    d.apply(Event::Resize { band: "detail".into(), index: 0, width_mm: 20.0, height_mm: 9_000.0 });
    assert!(!d.status().is_empty());
}

#[test]
fn insert_adds_each_kind_to_the_selected_band_and_the_panel_edits_it() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    let before = d.session().report.report_footer.elements.len();
    for kind in ["Text", "Field", "Formula", "Total", "Page number", "Line", "Box"] {
        d.insert(kind);
    }
    assert_eq!(d.session().report.report_footer.elements.len(), before + 7, "{}", d.status());
    assert!(
        d.session().report.report_footer.elements.iter().any(|e| matches!(&e.content, Content::Formula { expression } if expression == "[branch]"))
    );
    // The panel's working copy follows the selection; a finished edit is one command.
    d.sync_draft();
    let Some((_, crate::Draft::Element(band, index, mut el))) = d.draft.take() else { panic!("an element is selected") };
    el.style.bold = true;
    d.run("report.setElement", serde_json::json!({"band": band, "index": index, "element": el}));
    d.sync_draft();
    assert!(matches!(&d.draft, Some((_, crate::Draft::Element(_, _, e))) if e.style.bold));
    // The yes/no and text formats have their editors.
    for format in [
        reportcraft_model::Format::Boolean { true_text: None, false_text: Some("–".into()) },
        reportcraft_model::Format::Text { case: Some(reportcraft_model::TextCase::Upper), prefix: "Ref. ".into(), suffix: String::new() },
    ] {
        el.format = Some(format.clone());
        d.run("report.setElement", serde_json::json!({"band": band, "index": index, "element": el}));
        d.sync_draft();
        assert!(frames(&mut d, 2) > 50, "{}", d.status());
        assert_eq!(d.session().report.report_footer.elements.get(index).and_then(|e| e.format.clone()), Some(format));
    }
    // Nothing selected: the report itself.
    d.selected = None;
    d.selected_band = None;
    d.sync_draft();
    assert!(matches!(&d.draft, Some((_, crate::Draft::Report(r))) if r.title == "Rentals by branch" && r.paper == "custom"));
    assert!(frames(&mut d, 2) > 50, "the panel draws every editor");
    // A new cross-tab shows every line, as tables do; nothing else grows unasked.
    d.selected_band = Some("report_footer".into());
    d.insert("Cross-tab");
    let elements = &d.session().report.report_footer.elements;
    assert!(elements.last().is_some_and(|e| matches!(e.content, Content::Crosstab { .. }) && e.can_grow));
    assert!(elements.iter().filter(|e| !matches!(e.content, Content::Crosstab { .. })).all(|e| !e.can_grow));
    // Its more totals in each cell have their editor, and the canvas names them all.
    let index = elements.len() - 1;
    let Some(mut cross) = elements.last().cloned() else { panic!("no cross-tab") };
    if let Content::Crosstab { more_values, .. } = &mut cross.content {
        let one = Some(reportcraft_model::Format::Number { decimals: 1, grouping: true });
        more_values.push(reportcraft_model::ChartValue { value: "days".into(), function: Some(reportcraft_model::AggregateFn::Avg), format: one });
    }
    d.run("report.setElement", serde_json::json!({"band": "report_footer", "index": index, "element": cross}));
    d.selected = Some(("report_footer".into(), index));
    d.sync_draft();
    assert!(
        matches!(&d.draft, Some((_, crate::Draft::Element(_, _, e))) if matches!(&e.content, Content::Crosstab { more_values, .. } if more_values.len() == 1))
    );
    assert!(frames(&mut d, 2) > 50, "{}", d.status());
    assert!(crate::canvas::label(&cross.content).ends_with(", AVERAGE([days]) / [branch] × [branch]"), "{}", crate::canvas::label(&cross.content));
}

/// Runs one frame with these pointer events (a 1400 × 900 window, as `frames`).
fn frame_with(ctx: &egui::Context, d: &mut Designer, events: Vec<egui::Event>) {
    let input =
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| d.ui(ui));
    out.textures_delta.clear();
}

fn pointer(ctx: &egui::Context, d: &mut Designer, from: egui::Pos2, to: egui::Pos2) {
    let press = |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame_with(ctx, d, vec![egui::Event::PointerMoved(from)]);
    frame_with(ctx, d, vec![press(from, true)]);
    for k in 1..=8 {
        let p = from + (to - from) * (k as f32 / 8.0);
        frame_with(ctx, d, vec![egui::Event::PointerMoved(p)]);
    }
    frame_with(ctx, d, vec![press(to, false)]);
    frame_with(ctx, d, vec![]);
}

#[test]
fn a_field_dragged_with_the_mouse_lands_in_the_band_under_it() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame_with(&ctx, &mut d, vec![]);
    }
    let detail = d.session().report.detail.elements.len();
    // `days` in the field list, onto the right of the detail band (see the designer screenshot).
    pointer(&ctx, &mut d, egui::pos2(20.0, 94.0), egui::pos2(700.0, 257.0));
    assert_eq!(d.session().report.detail.elements.len(), detail + 1, "{}", d.status());
    let added = d.session().report.detail.elements.last().map(|e| (e.content.clone(), e.x_mm));
    assert!(matches!(&added, Some((Content::Field { field }, x)) if field == "days" && *x > 100.0), "{added:?}");
    // Then the element dragged 20 px to the right: it moves by 20 / 3.5 mm, snapped.
    let x0 = d.session().report.detail.elements.last().map_or(0.0, |e| e.x_mm);
    let at = egui::pos2(178.0 + (x0 as f32 + 2.0) * 3.5, 257.0);
    pointer(&ctx, &mut d, at, at + egui::vec2(21.0, 0.0));
    let x1 = d.session().report.detail.elements.last().map_or(0.0, |e| e.x_mm);
    assert!((x1 - x0 - 6.0).abs() < 0.6, "moved from {x0} to {x1} mm");
}

#[test]
fn undo_and_redo_from_the_menu_and_the_keyboard() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let elements = d.session().report.detail.elements.len();
    d.insert("Text");
    assert_eq!(d.session().report.detail.elements.len(), elements + 1);
    d.undo();
    assert_eq!(d.session().report.detail.elements.len(), elements);
    d.redo();
    assert_eq!(d.session().report.detail.elements.len(), elements + 1);
    // Ctrl+Z through the window's input.
    let ctx = egui::Context::default();
    frame_with(&ctx, &mut d, vec![]);
    let key = |modifiers| egui::Event::Key { key: egui::Key::Z, physical_key: None, pressed: true, repeat: false, modifiers };
    frame_with(&ctx, &mut d, vec![key(egui::Modifiers::COMMAND)]);
    assert_eq!(d.session().report.detail.elements.len(), elements, "{}", d.status());
    frame_with(&ctx, &mut d, vec![key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT)]);
    assert_eq!(d.session().report.detail.elements.len(), elements + 1);
    // Undo past the start says so.
    for _ in 0..5 {
        d.undo();
    }
    assert!(d.status().contains("nothing to undo"), "{}", d.status());
}

#[test]
fn the_control_channel_runs_commands_as_an_agent() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let r = d.control("report.setProperties", &serde_json::json!({"title": "Remote"}));
    assert!(r.is_ok(), "{r:?}");
    assert_eq!(d.session().report.title, "Remote");
    assert!(d.preview().is_ok());
    // An agent: no raw database path, no confirmed print; the window's own policy comes back.
    let refused = d.control("data.loadSqlite", &serde_json::json!({"path": "/etc/passwd", "query": "SELECT 1"}));
    assert!(refused.is_err_and(|e| e.contains("saved connections only")));
    assert_eq!(d.session().policy, reportcraft_engine::Policy::PERSON);
    assert!(d.control("nope", &serde_json::json!({})).is_err_and(|e| e.contains("unknown method")));
    let state = d.control("ui.state", &serde_json::json!({})).unwrap_or_default();
    assert_eq!((state["title"].as_str(), state["undo"].as_u64()), (Some("Remote"), Some(2)));
}

#[test]
fn the_preview_panel_keeps_its_width_frame_after_frame() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let ctx = egui::Context::default();
    let width = |ctx: &egui::Context, d: &mut Designer| {
        let input =
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| d.ui(ui));
        out.textures_delta.clear();
        // The page's width in the preview.
        out.shapes
            .iter()
            .filter_map(|s| match &s.shape {
                // Pages, in the preview on the right (the canvas's bands are white too).
                egui::Shape::Rect(r) if r.fill == egui::Color32::WHITE && r.rect.left() > 900.0 => Some(r.rect.width()),
                _ => None,
            })
            .fold(0.0, f32::max)
    };
    let first = (0..3).map(|_| width(&ctx, &mut d)).last().unwrap_or(0.0);
    let later = (0..60).map(|_| width(&ctx, &mut d)).last().unwrap_or(0.0);
    assert!(first > 300.0 && (first - later).abs() < 1.0, "page {first} px wide, then {later} px");
}

#[test]
fn the_french_catalog_parses_and_translates() {
    static FR: &craft_i18n::Embedded = &[("fr", "", include_str!("../../../i18n/fr.tsv"))];
    let (i18n, problems) = craft_i18n::I18n::new(FR, &["fr"]);
    assert!(problems.is_empty(), "{problems:?}");
    assert!(i18n.check_all().is_empty(), "{:?}", i18n.check_all());
    let fr = i18n.from_code("fr").unwrap_or(craft_i18n::Lang::EN);
    assert_eq!(i18n.t(fr, "New report"), "Nouveau rapport");
    assert_eq!(craft_i18n::fmt(i18n.t(fr, "Group {n} header ({field})"), &[("n", "1"), ("field", "branch")]), "En-tête du groupe 1 (branch)");
    // Without catalogs (the default build), English.
    crate::set_language("fr");
    assert!(crate::language() == "en" || crate::language() == "fr");
    crate::set_language("en");
}

#[test]
fn structure_is_edited_in_one_window_and_parameters_reach_the_preview() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let mut draft = crate::structure::Draft::of(&d.session().report);
    let sort_keys = draft.sort.len();
    draft.sort.push(reportcraft_model::SortKey { field: "amount".into(), descending: true });
    draft.parameters.push(reportcraft_model::Parameter {
        required: true,
        kind: reportcraft_model::ParamType::Number,
        ..reportcraft_model::Parameter::text("min", "Minimum", None)
    });
    if let Some(g) = draft.groups.first_mut() {
        g.min_rows = Some(3);
    }
    d.structure = Some(draft);
    assert!(frames(&mut d, 2) > 50, "the window draws");
    let params = d.structure.as_ref().map(crate::structure::Draft::params).unwrap_or_default();
    assert!(d.run("report.setStructure", params).is_some(), "{}", d.status());
    assert_eq!(d.session().report.sort.len(), sort_keys + 1);
    assert_eq!(d.session().report.groups.first().and_then(|g| g.min_rows), Some(3), "rows together survive the window");
    // A required parameter with no value: the preview says so; given one, it renders.
    assert!(d.preview().is_err_and(|e| e.contains("min")));
    d.param_values.insert("min".into(), "100".into());
    d.revision += 1;
    assert!(d.preview().is_ok());
    d.check();
    assert!(!d.status().is_empty());
}

#[test]
fn print_connections_and_barcodes_from_the_designer() {
    let session = Session::with_saved_connections(reportcraft_connections_in_memory());
    let mut d = Designer::new(session, Box::new(NoDialogs));
    d.open_sample("rentals");
    // Print: the window opens with the printers; Check only says what would be sent.
    d.open_print();
    let check = d.print.as_ref().map(|p| p.params(false, &d.param_values)).unwrap_or_default();
    assert_eq!(check["confirm"], serde_json::json!(false));
    if reportcraft_has_fonts() {
        let r = d.run("file.print", check);
        assert!(r.is_some_and(|r| r["submitted"] == serde_json::json!(false)), "{}", d.status());
    }
    assert!(frames(&mut d, 2) > 0, "the print window draws");
    d.print = None;
    // Connections: save one, list it, test it, delete it.
    let dir = std::env::temp_dir().join(format!("reportcraft-designer-conn-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let db = dir.join("x.db");
    std::fs::write(&db, b"").unwrap_or_default();
    d.open_connections();
    if let Some(c) = d.connections.as_mut() {
        c.name = "local".into();
        c.path = db.display().to_string();
    }
    let params = d.connections.as_ref().map(crate::forms::Connections::params).unwrap_or_default();
    assert!(d.run("data.saveConnection", params).is_some(), "{}", d.status());
    assert_eq!(d.connection_list().len(), 1);
    assert!(d.run("data.testConnection", serde_json::json!({"name": "local"})).is_some(), "{}", d.status());
    assert!(frames(&mut d, 2) > 0, "the connections window draws");
    assert!(d.run("data.deleteConnection", serde_json::json!({"name": "local", "confirm": true})).is_some());
    assert!(d.connection_list().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
    // A SQL Server connection: the port follows the kind until one is typed.
    if let Some(c) = d.connections.as_mut() {
        c.set_kind("sqlserver");
        assert_eq!(c.port, 1433);
        c.port = 14339;
        c.set_kind("postgres");
        assert_eq!(c.port, 14339);
        c.set_kind("sqlserver");
        (c.name, c.user, c.database, c.password) = ("erp".into(), "rc".into(), "rent".into(), "hunter2".into());
        c.pictures = " /srv/odoo/filestore/rent ".into();
    }
    assert!(frames(&mut d, 2) > 0, "the SQL Server form draws");
    let params = d.connections.as_ref().map(crate::forms::Connections::params).unwrap_or_default();
    assert_eq!(params["kind"], serde_json::json!("sqlserver"));
    assert_eq!(params["pictures"], serde_json::json!("/srv/odoo/filestore/rent"));
    assert!(d.run("data.saveConnection", params).is_some(), "{}", d.status());
    assert_eq!(d.connection_list().first().map(|c| c.1.as_str()), Some("sqlserver"));
    assert!(d.run("data.deleteConnection", serde_json::json!({"name": "erp", "confirm": true})).is_some());
    // A barcode, inserted and drawn.
    d.selected_band = Some("detail".into());
    d.insert("Barcode");
    assert!(d.session().report.detail.elements.iter().any(|e| matches!(e.content, Content::Barcode { .. })));
    d.sync_draft();
    assert!(frames(&mut d, 2) > 50);
}

fn reportcraft_connections_in_memory() -> reportcraft_connections::Connections {
    reportcraft_connections::Connections::in_memory()
}

fn reportcraft_has_fonts() -> bool {
    reportcraft_pdf::Fonts::find().is_ok()
}

#[test]
fn a_report_that_names_its_data_loads_it_when_opened() {
    let dir = std::env::temp_dir().join(format!("reportcraft-designer-bound-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap_or_default();
    let db = dir.join("shop.db");
    if let Ok(c) = rusqlite::Connection::open(&db) {
        let _ = c.execute_batch(
            "CREATE TABLE rentals (branch TEXT, item TEXT, days INTEGER, amount REAL);
             INSERT INTO rentals VALUES ('Lyon', 'Lift', 3, 90), ('Paris', 'Saw', 1, 20);",
        );
    }
    let session = Session::with_saved_connections(reportcraft_connections_in_memory());
    let mut d = Designer::new(session, Box::new(NoDialogs));
    assert!(
        d.run("data.saveConnection", serde_json::json!({"name": "shop", "kind": "sqlite", "path": db.display().to_string(), "confirm": true}))
            .is_some()
    );
    // Loading through the form keeps the connection's name and the query in the report.
    d.open_sample("rentals");
    let form = crate::SavedQuery::of(&d.session().report);
    assert!(form.keep && form.name.is_empty());
    d.load_saved("shop", "SELECT * FROM rentals", true);
    assert_eq!(d.session().rows.rows.len(), 2, "{}", d.status());
    assert_eq!(d.session().report.data.as_ref().map(|b| b.connection.as_str()), Some("shop"));
    let form = crate::SavedQuery::of(&d.session().report);
    assert_eq!((form.name.as_str(), form.query.as_str()), ("shop", "SELECT * FROM rentals"));
    let file = dir.join("bound.rcr.json");
    d.save_report(&file);
    // Opened again in a fresh window, it brings its rows.
    let mut e = Designer::new(Session::with_saved_connections(reportcraft_connections_in_memory()), Box::new(NoDialogs));
    e.open_report(&file);
    assert!(e.status().contains("not loaded"), "connection unknown here: {}", e.status());
    assert!(
        e.run("data.saveConnection", serde_json::json!({"name": "shop", "kind": "sqlite", "path": db.display().to_string(), "confirm": true}))
            .is_some()
    );
    e.open_report(&file);
    assert_eq!(e.session().rows.rows.len(), 2, "{}", e.status());
    assert!(e.load_report_data());
    assert!(frames(&mut e, 2) > 50, "the report draws with its data");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Answers every "open" with one file.
struct OpenWith(PathBuf);

impl crate::Dialogs for OpenWith {
    fn open(&self, _: &str, _: &[&str]) -> Option<PathBuf> {
        Some(self.0.clone())
    }

    fn save(&self, _: &str, _: &str, _: &str) -> Option<PathBuf> {
        None
    }
}

#[test]
fn an_inserted_image_embeds_the_chosen_picture_and_shows_it() {
    let dir = std::env::temp_dir().join(format!("reportcraft-ui-picture-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("logo.png");
    let rgba = reportcraft_layout::pixels::Rgba { width: 4, height: 2, pixels: [10, 90, 200, 255].repeat(8) };
    std::fs::write(&file, reportcraft_layout::pixels::encode_png(&rgba).unwrap()).unwrap();
    let mut d = Designer::new(Session::default(), Box::new(OpenWith(file.clone())));
    d.open_sample("rentals");
    d.selected_band = Some("report_header".into());
    d.insert("Image");
    let el = d.session().report.report_header.elements.last().cloned().unwrap();
    assert!(matches!(&el.content, Content::Image { data: Some(data), field: None, .. } if data.0.len() > 8), "{}", d.status());
    let pictures = |d: &mut Designer| {
        d.preview()
            .map(|doc| doc.pages.iter().flat_map(|p| &p.items).filter(|i| matches!(i.shape, Some(reportcraft_layout::Shape::Image { .. }))).count())
    };
    assert_eq!(pictures(&mut d), Ok(1));
    assert!(frames(&mut d, 2) > 50, "the canvas and the preview paint the picture");
    // A file that isn't a picture: nothing embedded, the reason in the status line.
    std::fs::write(&file, b"not a picture").unwrap();
    d.selected_band = Some("detail".into());
    d.selected = None;
    d.insert("Image");
    let el = d.session().report.detail.elements.last().cloned().unwrap();
    assert!(matches!(&el.content, Content::Image { data: None, field: Some(_), .. }), "falls back to a field");
    assert!(d.status().contains("not a PNG, JPEG, WebP or GIF"), "{}", d.status());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_detail_band_panel_sets_page_breaks_and_rows_per_page() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected = None;
    d.selected_band = Some("detail".into());
    d.sync_draft();
    let Some((_, crate::Draft::Band(band, mut b))) = d.draft.take() else { panic!("the detail band is selected") };
    assert_eq!(band, "detail");
    b.page_break_after_if = Some("[days] > 9".into());
    b.rows_per_page = Some(12);
    d.run("report.setBand", serde_json::json!({"band": band, "page_break_after_if": b.page_break_after_if, "rows_per_page": b.rows_per_page}));
    d.sync_draft();
    assert!(matches!(&d.draft, Some((_, crate::Draft::Band(_, b))) if b.rows_per_page == Some(12)));
    assert!(frames(&mut d, 2) > 50, "{}", d.status());
    assert_eq!(d.session().report.detail.page_break_after_if.as_deref(), Some("[days] > 9"));
    // The page footer's panel: not on the first page.
    d.selected_band = Some("page_footer".into());
    d.sync_draft();
    assert!(matches!(&d.draft, Some((_, crate::Draft::Band(name, _))) if name == "page_footer"));
    d.run("report.setBand", serde_json::json!({"band": "page_footer", "hide_on_first_page": true}));
    assert!(frames(&mut d, 2) > 50, "{}", d.status());
    assert!(d.session().report.page_footer.hide_on_first_page);
}

#[test]
fn the_preview_shows_what_the_layout_warns_about() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    assert!(d.preview().is_ok_and(|doc| doc.warnings.is_empty()));
    let qr = serde_json::json!({"band": "detail", "element": {"x_mm": 150, "y_mm": 0, "width_mm": 4, "height_mm": 4,
        "content": {"kind": "barcode", "symbology": "qr", "text": "https://example.com/rentals/2026/000123456"}}});
    assert!(d.run("report.addElement", qr).is_some(), "{}", d.status());
    assert!(d.preview().is_ok_and(|doc| doc.warnings.len() == 1));
    // The warning is drawn above the pages.
    let ctx = egui::Context::default();
    let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| d.ui(ui));
    out.textures_delta.clear();
    let shown = out.shapes.iter().any(|s| match &s.shape {
        egui::Shape::Text(t) => t.galley.text().starts_with('⚠'),
        _ => false,
    });
    assert!(shown, "the warning is in the preview panel");
}

#[test]
fn exports_keep_the_pages_asked_for() {
    let dir = std::env::temp_dir().join(format!("rc-export-pages-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let mut csv = String::from("branch,item,days,amount\n");
    for i in 0..200 {
        csv.push_str(&format!("Lyon,Scaffold tower {i},{},{}\n", i % 30 + 1, i * 10));
    }
    assert!(d.run("data.loadCsv", serde_json::json!({"csv": csv})).is_some(), "{}", d.status());
    let pages_of = |d: &mut Designer| d.preview().map(|doc| doc.pages.len()).unwrap_or_default();
    let all = pages_of(&mut d);
    assert!(all > 1, "the sample runs over several pages");
    let html = dir.join("r.html");
    d.set_export_pages("2");
    d.export("html", &html);
    assert!(d.status().starts_with("exported"), "{}", d.status());
    let text = std::fs::read_to_string(&html).unwrap_or_default();
    assert_eq!(text.matches("class=\"page\"").count(), 1, "one page kept");
    // Excel has no pages: the range doesn't apply to it.
    d.export("xlsx", &dir.join("r.xlsx"));
    assert!(d.status().starts_with("exported"), "{}", d.status());
    // A range past the end says so instead of writing an empty file.
    d.set_export_pages(&format!("{}-", all + 1));
    d.export("pdf", &dir.join("r.pdf"));
    assert!(!d.status().starts_with("exported"), "{}", d.status());
    assert!(!dir.join("r.pdf").exists());
    d.set_export_pages(" ");
    d.export("html", &html);
    let text = std::fs::read_to_string(&html).unwrap_or_default();
    assert_eq!(text.matches("class=\"page\"").count(), all, "all pages again");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_interactive_html_export_holds_a_view_for_each_click() {
    let dir = std::env::temp_dir().join(format!("rc-export-interactive-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("Chart");
    // Every page, even with pages picked for the other exports.
    d.set_export_pages("1");
    let html = dir.join("board.html");
    d.export_interactive(&html);
    assert!(d.status().starts_with("exported"), "{}", d.status());
    let text = std::fs::read_to_string(&html).unwrap_or_default();
    assert!(text.matches("<section class=\"rc-view\"").count() > 1 && text.contains("data-go="), "{text}");
    assert!(painted_texts(&mut d).iter().all(|t| t != "Export interactive HTML…"), "in the File menu, closed");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_subreport_shows_its_dataset_links_and_options() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let csv = "branch,paid\nLyon,120\nGrenoble,80\n";
    assert!(d.run("data.loadCsv", serde_json::json!({"csv": csv, "dataset": "payments"})).is_some(), "{}", d.status());
    let sub = serde_json::json!({"band": "report_footer", "element": {"x_mm": 0, "y_mm": 0, "width_mm": 80, "height_mm": 5,
        "content": {"kind": "subreport", "dataset": "payments", "links": [{"parent": "branch", "child": "branch"}],
            "report": reportcraft_model::Report::new("payments")}}});
    assert!(d.run("report.addElement", sub).is_some(), "{}", d.status());
    let index = d.session().report.report_footer.elements.len() - 1;
    d.selected = Some(("report_footer".into(), index));
    d.sync_draft();
    // The panel draws the dataset, the link's two fields and the options.
    let ctx = egui::Context::default();
    let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| d.ui(ui));
    out.textures_delta.clear();
    let texts: Vec<String> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    for wanted in ["rows from", "payments", "where", "branch", "titles on each page", "hide when it has no rows"] {
        assert!(texts.iter().any(|t| t == wanted), "{wanted} in {texts:?}");
    }
    // An edit made there is one command, as for the other elements.
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the subreport is selected") };
    if let reportcraft_model::Content::Subreport { repeat_header, .. } = &mut el.content {
        *repeat_header = true;
    }
    assert!(d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el})).is_some(), "{}", d.status());
    assert!(matches!(&d.session().report.report_footer.elements[index].content, reportcraft_model::Content::Subreport { repeat_header: true, .. }));
}

#[test]
fn a_subreport_hands_its_results_to_the_report() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let csv = "branch,paid\nLyon,120\nGrenoble,80\nLyon,30\n";
    assert!(d.run("data.loadCsv", serde_json::json!({"csv": csv, "dataset": "payments"})).is_some(), "{}", d.status());
    let sub = serde_json::json!({"band": "detail", "element": {"x_mm": 0, "y_mm": 0, "width_mm": 80, "height_mm": 5,
        "content": {"kind": "subreport", "dataset": "payments", "links": [{"parent": "branch", "child": "branch"}],
            "results": [{"name": "paid_total", "function": "sum", "field": "paid"}],
            "report": reportcraft_model::Report::new("payments")}}});
    assert!(d.run("report.addElement", sub).is_some(), "{}", d.status());
    let shown = serde_json::json!({"band": "report_footer", "element": {"x_mm": 0, "y_mm": 0, "width_mm": 80, "height_mm": 5,
        "content": {"kind": "formula", "expression": "\"paid: \" & MAX([paid_total])"}}});
    assert!(d.run("report.addElement", shown).is_some(), "{}", d.status());
    assert!(d.field_names().contains(&"paid_total".to_owned()), "a field of the report");
    let index = d.session().report.detail.elements.len() - 1;
    d.selected = Some(("detail".into(), index));
    d.sync_draft();
    let ctx = egui::Context::default();
    let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| d.ui(ui));
    out.textures_delta.clear();
    let texts: Vec<String> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect();
    for wanted in ["paid_total", "Add a result", "Subreport results"] {
        assert!(texts.iter().any(|t| t == wanted), "{wanted} in {texts:?}");
    }
    // Lyon's payments, 120 + 30, are the largest result.
    let preview =
        d.preview().map(|doc| doc.pages.iter().flat_map(|p| p.items.iter().map(|i| i.text.clone())).collect::<Vec<_>>()).unwrap_or_default();
    assert!(preview.iter().any(|t| t == "paid: 150"), "{preview:?}");
    // Taking them off is one command, as any edit of the panel.
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the subreport is selected") };
    if let reportcraft_model::Content::Subreport { results, .. } = &mut el.content {
        results.clear();
    }
    assert!(d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el})).is_some(), "{}", d.status());
    assert!(d.session().report.subreport_results().is_empty());
}

#[test]
fn exports_of_a_label_sheet_skip_the_labels_already_used() {
    let dir = std::env::temp_dir().join(format!("rc-export-labels-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let html = dir.join("r.html");
    let export = |d: &mut Designer| {
        d.export("html", &html);
        let ok = d.status().starts_with("exported");
        (ok, std::fs::read_to_string(&html).unwrap_or_default())
    };
    // Not a sheet of labels: the setting doesn't apply.
    d.set_export_skip_labels(100_000);
    assert!(export(&mut d).0, "{}", d.status());
    assert!(d.run("report.setProperties", serde_json::json!({"page": {"columns": 3}})).is_some(), "{}", d.status());
    // More labels than the first sheet holds: the engine refuses, so the setting reached it.
    let (ok, _) = export(&mut d);
    assert!(!ok && d.status().contains("labels to skip"), "{}", d.status());
    d.set_export_skip_labels(0);
    let (_, full) = export(&mut d);
    d.set_export_skip_labels(2);
    let (ok, skipped) = export(&mut d);
    assert!(ok, "{}", d.status());
    assert_ne!(full, skipped, "the labels moved");
    // Excel has no labels: the setting is left out rather than refused.
    d.export("xlsx", &dir.join("r.xlsx"));
    assert!(d.status().starts_with("exported"), "{}", d.status());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_edit_menu_names_the_step_it_undoes() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    assert_eq!(d.menu_steps(), (Some("Undo Open sample".to_owned()), None), "the command's label by default");
    d.insert("Text");
    assert_eq!(d.menu_steps(), (Some("Undo Add element".to_owned()), None));
    let index = d.session().report.detail.elements.len() - 1;
    d.apply(crate::canvas::Event::Move { band: "detail".into(), index, to: "detail".into(), x_mm: 30.0, y_mm: 0.0 });
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Move element"));
    d.apply(crate::canvas::Event::Resize { band: "detail".into(), index, width_mm: 40.0, height_mm: 5.0 });
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Resize element"));
    // A move that changes nothing makes no step, and doesn't rename the last one.
    d.apply(crate::canvas::Event::Move { band: "detail".into(), index, to: "detail".into(), x_mm: 30.0, y_mm: 0.0 });
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Resize element"));
    d.undo();
    assert_eq!(d.status(), "undone: Resize element");
    assert_eq!(d.menu_steps(), (Some("Undo Move element".to_owned()), Some("Redo Resize element".to_owned())));
    // In French, from the catalog (the default build embeds none).
    static FR: &craft_i18n::Embedded = &[("fr", "", include_str!("../../../i18n/fr.tsv"))];
    let (i18n, _) = craft_i18n::I18n::new(FR, &["fr"]);
    let fr = i18n.from_code("fr").unwrap_or(craft_i18n::Lang::EN);
    let entry = |menu: &str, step: &str| craft_i18n::fmt(i18n.t(fr, menu), &[("step", i18n.t(fr, step))]);
    assert_eq!(entry("Undo {step}", "Move element"), "Annuler : Déplacer l'élément");
    assert_eq!(entry("Redo {step}", "Element properties"), "Rétablir : Propriétés de l'élément");
}

#[test]
fn a_kpi_tile_is_inserted_named_and_drawn() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("KPI tile");
    let tile = d.session().report.report_footer.elements.iter().find(|e| matches!(e.content, Content::Kpi { .. })).cloned();
    let Some(tile) = tile else { panic!("no tile in the report footer") };
    assert_eq!((tile.width_mm, tile.height_mm), (55.0, 25.0));
    // It totals the first numeric field (`days`), not the first field (`branch`, a text).
    assert!(matches!(&tile.content, Content::Kpi { function: reportcraft_model::AggregateFn::Sum, target: None, value, .. } if value == "days"));
    assert_eq!(crate::props::kind_of(&tile.content), "KPI tile");
    assert!(crate::canvas::label(&tile.content).ends_with("SUM([days])"), "{}", crate::canvas::label(&tile.content));
    // Its menu entry and property labels are in the French catalogue.
    static FR: &craft_i18n::Embedded = &[("fr", "", include_str!("../../../i18n/fr.tsv"))];
    let (i18n, _) = craft_i18n::I18n::new(FR, &["fr"]);
    let fr = i18n.from_code("fr").unwrap_or(craft_i18n::Lang::EN);
    for (en, fr_text) in
        [("KPI tile", "Indicateur (KPI)"), ("Caption", "Légende"), ("target", "objectif"), ("lower is better", "plus bas, c'est mieux")]
    {
        assert_eq!(i18n.t(fr, en), fr_text);
    }
    d.sync_draft();
    assert!(frames(&mut d, 2) > 50);
}

#[test]
fn a_kpi_target_is_a_number_or_a_formula_from_the_panel() {
    use reportcraft_model::Target;
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("KPI tile");
    d.sync_draft();
    // No target: the choice says so, and nothing about lower being better.
    let panel = panel_texts(&mut d);
    assert!(panel.iter().any(|t| t == "target") && !panel.iter().any(|t| t == "lower is better"), "{panel:?}");
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the tile is selected") };
    let Content::Kpi { target, .. } = &mut el.content else { panic!("a tile") };
    *target = Some(Target::Formula("SUM([days]) * 1.1".into()));
    d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el}));
    d.sync_draft();
    // A formula, written in its field; the preview shows the target it works out.
    let panel = panel_texts(&mut d);
    assert!(panel.iter().any(|t| t == "formula") && panel.iter().any(|t| t == "SUM([days]) * 1.1"), "{panel:?}");
    assert!(panel.iter().any(|t| t == "lower is better"), "{panel:?}");
    d.refresh_preview();
    let doc = d.preview.document.clone().unwrap_or_else(|| panic!("no preview: {:?}", d.preview.error));
    assert!(doc.pages.iter().flat_map(|p| &p.items).any(|i| i.text.starts_with("Target ") && i.text.ends_with(" · 91%")), "{doc:?}");
}

#[test]
fn a_page_fitted_to_its_content_shows_its_size_and_widens_the_canvas() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.run("report.load", serde_json::json!({"json": r#"{"format_version": 1, "title": "Board", "page": {"margin_mm": 10, "fit_to_content": true}, "report_header": {"height_mm": 30, "elements": [{"x_mm": 0, "y_mm": 0, "width_mm": 120, "height_mm": 20, "content": {"kind": "text", "text": "Sales"}}]}}"#}));
    // A4 is 190 mm wide inside its margins: room to place more, though the page is 140 mm.
    assert_eq!(canvas::canvas_width(&d.session().report), 190.0);
    let doc = d.preview().map(|doc| (doc.width_mm, doc.height_mm));
    assert_eq!(doc, Ok((140.0, 50.0)));
    assert!(painted_texts(&mut d).iter().any(|t| t == "page 140 × 50 mm"), "{:?}", painted_texts(&mut d));
    // An element placed past the paper widens the canvas with the page.
    let far = serde_json::json!({"x_mm": 200, "y_mm": 0, "width_mm": 60, "height_mm": 20, "content": {"kind": "text", "text": "Far"}});
    d.run("report.addElement", serde_json::json!({"band": "report_header", "element": far}));
    assert_eq!(canvas::canvas_width(&d.session().report), 260.0);
    assert_eq!(d.preview().map(|doc| doc.width_mm), Ok(280.0));
    // A page on paper says nothing of its size and keeps the paper's body.
    d.run("report.setProperties", serde_json::json!({"page": {"fit_to_content": false}}));
    assert_eq!(canvas::canvas_width(&d.session().report), 190.0);
    assert!(!painted_texts(&mut d).iter().any(|t| t.starts_with("page ")));
}

#[test]
fn a_kpi_trend_is_a_date_field_and_a_period_from_the_panel() {
    use reportcraft_model::{Period, Trend};
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("KPI tile");
    d.sync_draft();
    // No trend: no period to choose.
    let panel = panel_texts(&mut d);
    assert!(panel.iter().any(|t| t == "trend") && !panel.iter().any(|t| t == "month"), "{panel:?}");
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the tile is selected") };
    let Content::Kpi { trend, .. } = &mut el.content else { panic!("a tile") };
    *trend = Some(Trend { date: "item".into(), period: Period::Quarter });
    d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el}));
    d.sync_draft();
    let panel = panel_texts(&mut d);
    assert!(panel.iter().any(|t| t == "item") && panel.iter().any(|t| t == "quarter"), "{panel:?}");
}

#[test]
fn a_drop_down_or_range_slicer_opens_its_choices_and_they_filter() {
    use reportcraft_layout::{Choice, Pick};
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let slicer = |display: &str| serde_json::json!({"x_mm": 0, "y_mm": 0, "width_mm": 60, "height_mm": 20, "content": {"kind": "slicer", "field": "days", "display": display}});
    d.run("report.addElement", serde_json::json!({"band": "report_header", "element": slicer("dropdown")}));
    let doc = d.preview().cloned().unwrap_or_else(|e| panic!("no preview: {e}"));
    let items: Vec<reportcraft_layout::Item> = doc.pages.iter().flat_map(|p| p.items.clone()).collect();
    // A click anywhere on it picks its choices, and opens them rather than filtering.
    let Some(frame) = items.iter().find(|i| i.pick.as_ref().is_some_and(|p| p.choices.is_some())) else { panic!("no choices: {items:?}") };
    let inside = egui::pos2((frame.x_mm + 3.0) as f32, (frame.y_mm + frame.height_mm - 2.0) as f32);
    let Some(pick) = crate::preview::pick_at(&items, egui::Pos2::ZERO, inside, 1.0).cloned() else { panic!("nothing picked") };
    let offered: Vec<String> = pick.choices.iter().flat_map(|c| c.values.iter().map(|v| v.key.clone())).collect();
    assert_eq!(offered, ["2", "3", "4", "5", "7", "9", "12"]);
    d.picked(pick.clone(), false, Some(egui::pos2(300.0, 200.0)));
    assert!(d.session().filters.is_empty() && d.chooser.is_some());
    let painted = painted_texts(&mut d);
    assert!(["days", "All", "12"].iter().all(|t| painted.iter().any(|p| p == t)), "{painted:?}");
    // What the window's tick boxes and sliders send.
    d.run("view.setFilter", serde_json::json!({"field": "days", "values": ["3", "4"]}));
    assert_eq!(crate::chooser::filter_text(&d.session().filters[0]), "3, 4");
    d.chooser = None;
    // A range: its sliders sit on the bounds the filter keeps; the whole span is no filter.
    let choices: Vec<Choice> = offered.iter().map(|k| Choice { key: k.clone(), text: k.clone() }).collect();
    let range = |from: &str, to: &str| reportcraft_engine::ViewFilter {
        field: "days".into(),
        values: Vec::new(),
        range: Some(reportcraft_layout::Range { from: Some(from.into()), to: Some(to.into()) }),
    };
    assert_eq!(crate::chooser::span(&choices, None), (0, 6));
    assert_eq!(crate::chooser::span(&choices, Some(&range("4", "10"))), (2, 5), "4 to 9");
    assert_eq!(crate::chooser::span(&choices, Some(&range("13", "20"))), (6, 6));
    assert_eq!(crate::chooser::span_filter("days", &choices, (5, 1)), serde_json::json!({"field": "days", "from": "3", "to": "9"}));
    assert_eq!(crate::chooser::span_filter("days", &choices, (0, 6)), serde_json::json!({"field": "days"}));
    assert_eq!(crate::chooser::filter_text(&range("4", "10")), "4 – 10");
    // A range slicer opens two sliders, named by its values.
    d.run("report.setElement", serde_json::json!({"band": "report_header", "index": 0, "element": slicer("range")}));
    let doc = d.preview().cloned().unwrap_or_else(|e| panic!("no preview: {e}"));
    let pick: Option<Pick> =
        doc.pages.iter().flat_map(|p| &p.items).find_map(|i| i.pick.clone().filter(|p| p.choices.as_ref().is_some_and(|c| c.range)));
    let Some(pick) = pick else { panic!("no range choices") };
    d.picked(pick, false, None);
    let painted = painted_texts(&mut d);
    assert!(["from", "to", "Clear"].iter().all(|t| painted.iter().any(|p| p == t)), "{painted:?}");
    // A pick without choices still filters at once.
    d.chooser = None;
    d.picked(Pick { field: "branch".into(), value: "Lyon".into(), choices: None }, false, None);
    assert!(d.chooser.is_none() && d.session().filters.iter().any(|f| f.field == "branch"));
}

#[test]
fn the_viewer_s_filters_are_saved_as_a_bookmark_shown_above_the_preview_and_applied_back() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let painted = painted_texts(&mut d);
    assert!(!painted.iter().any(|t| t == "Bookmarks:" || t == "Save as bookmark"), "no bar without filters nor bookmarks");
    // Filtered: the filters can be saved under a name.
    d.run("view.setFilter", serde_json::json!({"field": "branch", "values": ["Grenoble"]}));
    assert!(painted_texts(&mut d).iter().any(|t| t == "Save as bookmark"));
    d.bookmark_name = " Grenoble ".into();
    d.save_bookmark();
    assert!(d.bookmark_name.is_empty(), "{}", d.status());
    assert_eq!(d.session().report.bookmarks.first().map(|b| b.name.as_str()), Some("Grenoble"));
    // Unfiltered, the bookmark stays above the preview; applying it filters again.
    d.run("view.clearFilters", serde_json::json!({}));
    let painted = painted_texts(&mut d);
    assert!(painted.iter().any(|t| t == "Bookmarks:") && painted.iter().any(|t| t == "Grenoble"), "{painted:?}");
    d.run("view.applyBookmark", serde_json::json!({"name": "grenoble"}));
    assert_eq!(d.session().filters.first().map(|f| f.values.clone()), Some(vec!["Grenoble".to_owned()]));
    // A name that can't name one stays typed, with the error in the status line.
    d.bookmark_name = "x".repeat(81);
    d.save_bookmark();
    assert!(d.bookmark_name.len() == 81 && d.status().contains("view.saveBookmark"), "{}", d.status());
}

#[test]
fn clicking_a_chart_category_filters_the_preview() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("Chart");
    d.refresh_preview();
    let doc = d.preview.document.clone().unwrap_or_else(|| panic!("no preview: {:?}", d.preview.error));
    let items: Vec<reportcraft_layout::Item> = doc.pages.iter().flat_map(|p| p.items.clone()).collect();
    // The bar of Grenoble, found where it is drawn (1 px per mm, from the page's corner).
    let bar = items
        .iter()
        .find(|i| matches!(i.shape, Some(reportcraft_layout::Shape::Rect { .. })) && i.pick.as_ref().is_some_and(|p| p.value == "Grenoble"));
    let Some(bar) = bar else { panic!("no bar for Grenoble") };
    let centre = egui::pos2((bar.x_mm + bar.width_mm / 2.0) as f32, (bar.y_mm + bar.height_mm / 2.0) as f32);
    let pick = crate::preview::pick_at(&items, egui::Pos2::ZERO, centre, 1.0).cloned();
    let Some(pick) = pick else { panic!("nothing picked at the bar") };
    assert_eq!((pick.field.as_str(), pick.value.as_str()), ("branch", "Grenoble"));
    // A click filters on it, the preview shows its rows only, and the report doesn't change.
    let history = d.session().history();
    d.toggle_filter(&pick, false);
    assert_eq!(d.session().filters, [reportcraft_engine::ViewFilter { field: "branch".into(), values: vec!["Grenoble".into()], range: None }]);
    assert_eq!(d.session().history(), history);
    d.refresh_preview();
    let shown: Vec<reportcraft_layout::Item> = d.preview.document.iter().flat_map(|doc| doc.pages.iter().flat_map(|p| p.items.clone())).collect();
    let texts: Vec<&str> = shown.iter().map(|i| i.text.as_str()).collect();
    // Grenoble's rentals only (Lyon's excavator and Annecy's lift are gone)…
    assert!(texts.contains(&"Generator 6 kVA") && !texts.contains(&"Mini excavator") && !texts.contains(&"Scissor lift"), "{texts:?}");
    // …while the chart it was picked from keeps every branch, the others faded.
    let bar = |branch: &str| {
        shown.iter().find_map(|i| match &i.shape {
            Some(reportcraft_layout::Shape::Rect { fill: Some(f), .. }) if i.pick.as_ref().is_some_and(|p| p.value == branch) => Some(f.clone()),
            _ => None,
        })
    };
    let (Some(grenoble), Some(lyon)) = (bar("Grenoble"), bar("Lyon")) else { panic!("bars missing: {texts:?}") };
    assert_ne!(grenoble, lyon, "Lyon faded, Grenoble not");
    // Ctrl adds another value; a click on the only value kept removes the filter.
    let lyon = reportcraft_layout::Pick { field: "branch".into(), value: "Lyon".into(), choices: None };
    d.toggle_filter(&lyon, true);
    assert_eq!(d.session().filters[0].values, ["Grenoble", "Lyon"]);
    d.toggle_filter(&pick, true);
    d.toggle_filter(&lyon, false);
    assert!(d.session().filters.is_empty());
    // The filter bar draws while a filter holds.
    d.toggle_filter(&lyon, false);
    assert!(frames(&mut d, 2) > 50);
}

#[test]
fn a_slicer_value_clicked_filters_the_report_and_stays_listed() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_header".into());
    d.insert("Filter control");
    let Some((band, index)) = d.selected.clone() else { panic!("nothing inserted") };
    let bands = d.session().report.bands();
    let Some(el) = bands.iter().find(|(n, _)| *n == band).and_then(|(_, b)| b.elements.get(index)) else { panic!("no element {band}/{index}") };
    assert!(matches!(&el.content, reportcraft_model::Content::Slicer { field, .. } if field == "branch"), "{:?}", el.content);
    let lines = |d: &Designer| -> Vec<reportcraft_layout::Item> {
        let doc = d.preview.document.clone().unwrap_or_else(|| panic!("no preview: {:?}", d.preview.error));
        doc.pages.iter().flat_map(|p| p.items.clone()).filter(|i| i.pick.as_ref().is_some_and(|p| p.field == "branch")).collect()
    };
    d.refresh_preview();
    let before = lines(&d);
    let Some(lyon) = before.iter().find(|i| i.text == "Lyon") else { panic!("Lyon not listed") };
    let at = egui::pos2((lyon.x_mm + 1.0) as f32, (lyon.y_mm + lyon.height_mm / 2.0) as f32);
    let Some(pick) = crate::preview::pick_at(&before, egui::Pos2::ZERO, at, 1.0).cloned() else { panic!("nothing picked") };
    d.toggle_filter(&pick, false);
    d.refresh_preview();
    // Every branch still listed (the slicer reads all the rows), Lyon's box ticked.
    let after = lines(&d);
    let names = |items: &[reportcraft_layout::Item]| items.iter().filter(|i| !i.text.is_empty()).map(|i| i.text.clone()).collect::<Vec<_>>();
    assert!(names(&after).len() >= 3 && names(&after) == names(&before)[..names(&after).len()], "{:?}", names(&after));
    let ticked: Vec<&str> = after
        .iter()
        .filter(|i| matches!(&i.shape, Some(reportcraft_layout::Shape::Rect { fill: Some(_), .. })))
        .filter_map(|i| i.pick.as_ref().map(|p| p.value.as_str()))
        .collect();
    assert_eq!(ticked, ["Lyon"]);
}

#[test]
fn a_pie_wedge_is_picked_by_its_shape_not_its_box() {
    // A wedge from the centre (10, 10) to the right and down: its box covers the whole circle.
    let wedge = reportcraft_layout::Item {
        x_mm: 0.0,
        y_mm: 0.0,
        width_mm: 20.0,
        height_mm: 20.0,
        style: reportcraft_model::TextStyle::default(),
        text: String::new(),
        shape: Some(reportcraft_layout::Shape::Polygon { points: vec![[10.0, 10.0], [20.0, 10.0], [10.0, 20.0]], fill: "#000".into() }),
        cell: None,
        pick: Some(reportcraft_layout::Pick { field: "f".into(), value: "v".into(), choices: None }),
        chart: None,
        angle: None,
    };
    let items = [wedge];
    assert!(crate::preview::pick_at(&items, egui::Pos2::ZERO, egui::pos2(13.0, 13.0), 1.0).is_some());
    assert!(crate::preview::pick_at(&items, egui::Pos2::ZERO, egui::pos2(5.0, 5.0), 1.0).is_none(), "inside the box, outside the wedge");
}

#[test]
fn a_turned_name_is_picked_along_its_turned_line_not_in_its_level_box() {
    // "2026-10-01" turned 45° about its top right corner (30, 20): it runs down to the left.
    let name = reportcraft_layout::Item {
        x_mm: 10.0,
        y_mm: 20.0,
        width_mm: 20.0,
        height_mm: 3.0,
        style: reportcraft_model::TextStyle { align: reportcraft_model::Align::Right, ..reportcraft_model::TextStyle::default() },
        text: "2026-10-01".into(),
        shape: None,
        cell: None,
        pick: Some(reportcraft_layout::Pick { field: "day".into(), value: "2026-10-01".into(), choices: None }),
        chart: None,
        angle: Some(45.0),
    };
    let items = [name];
    let s = std::f32::consts::FRAC_1_SQRT_2;
    // 10 mm along its line and 1.5 mm across it, below the level box.
    let along = egui::pos2(30.0 - 10.0 * s + 1.5 * s, 20.0 + 10.0 * s + 1.5 * s);
    assert!(crate::preview::pick_at(&items, egui::Pos2::ZERO, along, 1.0).is_some(), "{along:?}");
    assert!(crate::preview::pick_at(&items, egui::Pos2::ZERO, egui::pos2(12.0, 21.5), 1.0).is_none(), "in the level box only");
}

/// The texts a frame of the designer paints (labels, buttons, check boxes).
fn painted_texts(designer: &mut Designer) -> Vec<String> {
    texts_of_ui(designer, |d, ui| d.ui(ui))
}

/// The texts of the properties panel alone, all of it (the window's panel scrolls).
fn panel_texts(designer: &mut Designer) -> Vec<String> {
    texts_of_ui(designer, |d, ui| d.properties(ui))
}

fn texts_of_ui(designer: &mut Designer, draw: impl Fn(&mut Designer, &mut egui::Ui)) -> Vec<String> {
    fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
            _ => {}
        }
    }
    let ctx = egui::Context::default();
    let mut texts = Vec::new();
    for _ in 0..2 {
        let input =
            egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| draw(designer, ui));
        out.textures_delta.clear();
        texts = Vec::new();
        out.shapes.iter().for_each(|s| collect(&s.shape, &mut texts));
    }
    texts
}

#[test]
fn a_chart_drawn_in_the_designer_has_a_value_scale_and_the_panel_offers_it() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("Chart");
    let Some((band, index)) = d.selected.clone() else { panic!("nothing inserted") };
    let bands = d.session().report.bands();
    let Some(el) = bands.iter().find(|(n, _)| *n == band).and_then(|(_, b)| b.elements.get(index)) else { panic!("no element {band}/{index}") };
    assert!(matches!(&el.content, Content::Chart { axis: true, hide_values: false, .. }), "{:?}", el.content);
    let texts = painted_texts(&mut d);
    assert!(texts.iter().any(|t| t == "value scale") && texts.iter().any(|t| t == "data labels"), "{texts:?}");
    // A pie has no scale: the panel leaves the boxes out.
    d.sync_draft();
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the chart is selected") };
    if let Content::Chart { chart, .. } = &mut el.content {
        *chart = reportcraft_model::ChartKind::Pie;
    }
    d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el}));
    d.sync_draft();
    let texts = painted_texts(&mut d);
    assert!(texts.iter().any(|t| t == "pie") && !texts.iter().any(|t| t == "value scale"), "{texts:?}");
}

#[test]
fn a_chart_takes_more_values_as_its_series_instead_of_a_split_field() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("Chart");
    let texts = painted_texts(&mut d);
    assert!(texts.iter().any(|t| t == "more values") && texts.iter().any(|t| t == "series"), "{texts:?}");
    let panel = panel_texts(&mut d);
    assert!(panel.iter().any(|t| t == "Title") && !panel.iter().any(|t| t == "legend"), "one series, no legend: {panel:?}");
    d.sync_draft();
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the chart is selected") };
    let Content::Chart { value, more_values, .. } = &mut el.content else { panic!("a chart") };
    more_values.push(value.clone());
    let value = value.clone();
    d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el}));
    d.sync_draft();
    // The series are the values: no split field to choose, stacking offered; the canvas names both.
    let texts = panel_texts(&mut d);
    assert!(!texts.iter().any(|t| t == "series") && texts.iter().any(|t| t == "stacked"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "legend") && texts.iter().any(|t| t == "auto"), "where the legend goes: {texts:?}");
    let canvas = painted_texts(&mut d);
    assert!(canvas.iter().any(|t| t.contains(&format!("([{value}], [{value}])"))), "{canvas:?}");
}

#[test]
fn a_chart_split_into_series_offers_stacking_for_bars() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("Chart");
    let texts = painted_texts(&mut d);
    assert!(texts.iter().any(|t| t == "series") && !texts.iter().any(|t| t == "stacked"), "no series yet: {texts:?}");
    d.sync_draft();
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the chart is selected") };
    if let Content::Chart { series, .. } = &mut el.content {
        *series = Some("item".into());
    }
    d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el}));
    d.sync_draft();
    let texts = painted_texts(&mut d);
    assert!(texts.iter().any(|t| t == "stacked") && !texts.iter().any(|t| t == "100 %"), "{texts:?}");
    assert!(texts.iter().any(|t| t.ends_with("/ [branch], [item]")), "the canvas names the series: {texts:?}");
    // The preview draws the legend: one swatch and name per item.
    d.refresh_preview();
    let doc = d.preview.document.clone().unwrap_or_else(|| panic!("no preview: {:?}", d.preview.error));
    let legend: Vec<String> = doc
        .pages
        .iter()
        .flat_map(|p| p.items.iter())
        .filter(|i| i.pick.as_ref().is_some_and(|p| p.field == "item") && !i.text.is_empty())
        .map(|i| i.text.clone())
        .collect();
    assert!(legend.len() >= 3 && legend.iter().any(|t| t == "Scaffold tower"), "{legend:?}");
    // Stacked, the bars can show shares: "100 %".
    d.sync_draft();
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the chart is selected") };
    if let Content::Chart { stacked, .. } = &mut el.content {
        *stacked = true;
    }
    d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el}));
    d.sync_draft();
    let texts = painted_texts(&mut d);
    assert!(texts.iter().any(|t| t == "100 %"), "{texts:?}");
}

#[test]
fn a_scatter_takes_its_value_across_from_the_panel() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("Chart");
    d.sync_draft();
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the chart is selected") };
    let Content::Chart { chart, .. } = &mut el.content else { panic!("a chart") };
    *chart = reportcraft_model::ChartKind::Scatter;
    d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el.clone()}));
    d.sync_draft();
    // A scatter: a row for its value across, none for more values, stacks or a line.
    let panel = panel_texts(&mut d);
    assert!(panel.iter().any(|t| t == "scatter") && panel.iter().any(|t| t == "x axis"), "{panel:?}");
    assert!(!panel.iter().any(|t| t == "more values" || t == "line, right scale" || t == "x format"), "{panel:?}");
    let Content::Chart { x, .. } = &mut el.content else { panic!("a chart") };
    *x = Some(Box::new(reportcraft_model::ChartValue { value: "days".into(), function: None, format: None }));
    d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el}));
    d.sync_draft();
    // Its format once it has one; both values on the canvas.
    let panel = panel_texts(&mut d);
    assert!(panel.iter().any(|t| t == "x format"), "{panel:?}");
    let canvas = painted_texts(&mut d);
    assert!(canvas.iter().any(|t| t.starts_with("Scatter chart: ") && t.contains(" × SUM([days])")), "{canvas:?}");
}

#[test]
fn a_chart_takes_a_line_on_the_right_scale_from_the_panel() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    d.selected_band = Some("report_footer".into());
    d.insert("Chart");
    let panel = panel_texts(&mut d);
    assert!(panel.iter().any(|t| t == "line, right scale") && !panel.iter().any(|t| t == "line format"), "{panel:?}");
    d.sync_draft();
    let Some((_, crate::Draft::Element(band, i, mut el))) = d.draft.take() else { panic!("the chart is selected") };
    let Content::Chart { line, .. } = &mut el.content else { panic!("a chart") };
    *line =
        Some(Box::new(reportcraft_model::ChartValue { value: "days".into(), function: Some(reportcraft_model::AggregateFn::Count), format: None }));
    d.run("report.setElement", serde_json::json!({"band": band, "index": i, "element": el}));
    d.sync_draft();
    // Its field, function and format; a legend to tell it from the bars; named on the canvas.
    let panel = panel_texts(&mut d);
    assert!(panel.iter().any(|t| t == "line format") && panel.iter().any(|t| t == "COUNT") && panel.iter().any(|t| t == "legend"), "{panel:?}");
    let canvas = painted_texts(&mut d);
    assert!(canvas.iter().any(|t| t.ends_with(" + COUNT([days])")), "{canvas:?}");
}

#[test]
fn a_band_is_never_dragged_shorter_than_its_lowest_element() {
    let mut band = reportcraft_model::Band { height_mm: 10.0, ..Default::default() };
    // An empty band closes up to nothing, and snaps to the grid.
    assert_eq!(canvas::dragged_band_height(&band, -100.0, 3.5), 0.0);
    assert_eq!(canvas::dragged_band_height(&band, 7.0, 3.5), 12.0);
    assert_eq!(canvas::dragged_band_height(&band, 1.0, 3.5), 10.5, "0.29 mm rounds to the nearest half millimetre");
    // An element down to 6.2 mm: the band stops at 6.5 mm, the grid step past it.
    band.elements.push(canvas::FieldDrop::Field("x".into()).element(0.0, 1.2));
    assert_eq!(canvas::least_band_height(&band), 6.5);
    assert_eq!(canvas::dragged_band_height(&band, -100.0, 3.5), 6.5);
    // A zoom of nothing doesn't divide by zero.
    assert!(canvas::dragged_band_height(&band, 7.0, 0.0).is_finite());
}

#[test]
fn a_band_s_height_set_from_the_canvas_is_one_named_step() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let before = d.session().report.detail.height_mm;
    d.apply(crate::canvas::Event::BandHeight { band: "detail".into(), height_mm: before + 4.0 });
    assert_eq!(d.session().report.detail.height_mm, before + 4.0);
    assert_eq!(d.selected_band.as_deref(), Some("detail"), "the band is selected, its panel shows the new height");
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Resize band"));
    d.undo();
    assert_eq!(d.session().report.detail.height_mm, before);
    // A height the page can't hold is refused and says why.
    d.apply(crate::canvas::Event::BandHeight { band: "detail".into(), height_mm: 9_000.0 });
    assert_eq!(d.session().report.detail.height_mm, before);
    assert!(!d.status().is_empty());
}

#[test]
fn a_band_s_bottom_edge_dragged_with_the_mouse_sets_its_height() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame_with(&ctx, &mut d, vec![]);
    }
    let rect = |d: &Designer, name: &str| d.canvas.band_rects.iter().find(|(n, _)| n == name).map(|(_, r)| *r);
    let Some(detail) = rect(&d, "detail") else { panic!("the detail band is drawn: {:?}", d.canvas.band_rects) };
    let before = d.session().report.detail.height_mm;
    // Grabbed just below its bottom edge, left of every element, and pulled down 21 px: 6 mm at 3.5 px/mm.
    let at = egui::pos2(detail.left() + 1.0, detail.bottom() + 3.0);
    pointer(&ctx, &mut d, at, at + egui::vec2(0.0, 21.0));
    assert_eq!(d.session().report.detail.height_mm, before + 6.0, "{}", d.status());
    // The canvas draws it at its new height, and the bands below moved down with it.
    frame_with(&ctx, &mut d, vec![]);
    let Some(after) = rect(&d, "detail") else { panic!("drawn") };
    assert!((after.height() - detail.height() - 21.0).abs() < 0.5, "{detail:?} → {after:?}");
    // Pushed far up, it stops at its lowest element.
    let at = egui::pos2(after.left() + 1.0, after.bottom() + 3.0);
    pointer(&ctx, &mut d, at, at - egui::vec2(0.0, 300.0));
    let least = canvas::least_band_height(&d.session().report.detail);
    assert_eq!(d.session().report.detail.height_mm, least);
    assert!(least > 0.0);
}

#[test]
fn an_element_is_copied_pasted_beside_itself_and_into_another_band() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let detail = d.session().report.detail.elements.len();
    let Some(original) = d.session().report.detail.elements.first().cloned() else { panic!("the sample has a detail") };
    // Nothing copied yet: Paste says so and adds nothing.
    d.paste(None);
    assert_eq!(d.session().report.detail.elements.len(), detail);
    assert!(d.status().contains("copy an element first"), "{}", d.status());
    d.selected = Some(("detail".into(), 0));
    let json = d.copy_selected().unwrap_or_default();
    assert_eq!(
        crate::clipboard::elements_of(&json).map(|p| p[0].element.clone()),
        Some(original.clone()),
        "the system clipboard gets the element's JSON"
    );
    // Pasted into its own band: 2 mm right, and down as far as the band leaves room.
    d.paste(None);
    let band = d.session().report.detail.height_mm;
    let pasted = d.session().report.detail.elements.last().cloned();
    assert_eq!(pasted.as_ref().map(|e| (e.x_mm, e.content.clone())), Some((original.x_mm + 2.0, original.content.clone())));
    let y = pasted.map_or(-1.0, |e| e.y_mm);
    assert_eq!(y, (original.y_mm + 2.0).min(((band - original.height_mm) / 0.5).floor() * 0.5).max(0.0), "kept inside the band");
    assert_eq!(d.selected, Some(("detail".into(), detail)), "the copy is selected");
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Paste element"));
    // The next paste steps on from that copy.
    d.paste(None);
    assert_eq!(d.session().report.detail.elements.last().map(|e| e.x_mm), Some(original.x_mm + 4.0));
    // Into the report footer, selected as a band: same place there.
    d.selected = None;
    d.selected_band = Some("report_footer".into());
    let footer = d.session().report.report_footer.elements.len();
    d.paste(None);
    assert_eq!(d.session().report.report_footer.elements.len(), footer + 1);
    assert_eq!(d.selected, Some(("report_footer".into(), footer)));
    // Undo takes the pastes back one by one.
    d.undo();
    d.undo();
    d.undo();
    assert_eq!((d.session().report.detail.elements.len(), d.session().report.report_footer.elements.len()), (detail, footer));
}

#[test]
fn cut_removes_the_element_and_paste_brings_it_back_where_the_person_is() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let detail = d.session().report.detail.elements.len();
    let Some(original) = d.session().report.detail.elements.last().cloned() else { panic!("the sample has a detail") };
    d.selected = Some(("detail".into(), detail - 1));
    assert!(d.cut_selected().is_some());
    assert_eq!(d.session().report.detail.elements.len(), detail - 1);
    assert!(d.selected.is_none());
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Cut element"));
    // Pasted with nothing selected: back into the band it was cut from, beside where it was.
    d.paste(None);
    assert_eq!(d.session().report.detail.elements.last().map(|e| (e.x_mm, e.content.clone())), Some((original.x_mm + 2.0, original.content)));
}

#[test]
fn ctrl_d_duplicates_and_the_window_s_copy_and_paste_events_reach_the_designer() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let ctx = egui::Context::default();
    frame_with(&ctx, &mut d, vec![]);
    let detail = d.session().report.detail.elements.len();
    d.selected = Some(("detail".into(), 0));
    let key = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND };
    frame_with(&ctx, &mut d, vec![key(egui::Key::D)]);
    assert_eq!(d.session().report.detail.elements.len(), detail + 1, "{}", d.status());
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Duplicate element"));
    assert!(d.clipboard.is_none(), "duplicating leaves the clipboard alone");
    // The window's Copy, then Paste with text that isn't an element: the copied one is pasted.
    frame_with(&ctx, &mut d, vec![egui::Event::Copy]);
    let Some(copied) = d.clipboard.clone() else { panic!("copied") };
    frame_with(&ctx, &mut d, vec![egui::Event::Paste("hello".into())]);
    assert_eq!(d.session().report.detail.elements.len(), detail + 2);
    // The system clipboard still holds the copied element's JSON: Paste steps on from the last copy.
    let json = copied.text.clone();
    let x = d.clipboard.as_ref().map_or(0.0, |c| c.items[0].element.x_mm);
    frame_with(&ctx, &mut d, vec![egui::Event::Paste(json)]);
    assert_eq!(d.session().report.detail.elements.last().map(|e| e.x_mm), Some(x + 2.0), "not on top of the last copy");
    // An element's JSON from another window is pasted as it is written, into the selected band.
    let mut el = canvas::FieldDrop::Field("days".into()).element(10.0, 0.0);
    el.width_mm = 12.0;
    d.selected = None;
    d.selected_band = Some("report_footer".into());
    let footer = d.session().report.report_footer.elements.len();
    let text = serde_json::to_string(&el).unwrap_or_default();
    frame_with(&ctx, &mut d, vec![egui::Event::Paste(text)]);
    assert_eq!(d.session().report.report_footer.elements.last().map(|e| (e.x_mm, e.width_mm)), Some((10.0, 12.0)));
    assert_eq!(d.session().report.report_footer.elements.len(), footer + 1);
    // Cut from the window: the selected copy goes.
    frame_with(&ctx, &mut d, vec![egui::Event::Cut]);
    assert_eq!(d.session().report.report_footer.elements.len(), footer);
}

#[test]
fn pasted_text_is_an_element_only_when_it_reads_as_one() {
    assert!(crate::clipboard::elements_of("hello").is_none());
    assert!(crate::clipboard::elements_of("{\"x_mm\": 1}").is_none(), "an element needs its content and size");
    assert!(crate::clipboard::elements_of(&"{".repeat(30_000_000)).is_none(), "past the cap it isn't even read");
    let el = canvas::FieldDrop::Field("days".into()).element(1.0, 2.0);
    let read = crate::clipboard::elements_of(&serde_json::to_string(&el).unwrap_or_default());
    assert_eq!(read.map(|p| p[0].element.clone()), Some(el));
    assert!(crate::clipboard::elements_of("{\"elements\": []}").is_none(), "no elements, nothing to paste");
}

#[test]
fn several_elements_are_copied_pasted_cut_and_duplicated_in_one_step_and_stay_lined_up() {
    use crate::canvas::Event;
    let two = |band: &str| vec![(band.to_owned(), 0), (band.to_owned(), 1)];
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    // Two elements at different heights and off the grid, the lower one near the band's bottom.
    d.session.report.detail.height_mm = 12.0;
    for (el, (y, h)) in d.session.report.detail.elements.iter_mut().zip([(1.25, 4.0), (6.25, 5.0)]) {
        (el.y_mm, el.height_mm) = (y, h);
    }
    let start = d.session().report.clone();
    let count = start.detail.elements.len();
    let from: Vec<_> = start.detail.elements[..2].to_vec();
    let last_two = |d: &Designer, band: &str| {
        let bands = d.session().report.bands();
        let Some((_, b)) = bands.iter().find(|(n, _)| n == band) else { panic!("{band}") };
        b.elements[b.elements.len() - 2..].to_vec()
    };
    // Clicked in the other order: the copies still overlap as the originals do.
    d.apply(Event::SelectMany { items: two("detail").into_iter().rev().collect(), add: false });
    let text = d.copy_selected().unwrap_or_default();
    d.paste(None);
    let pasted = last_two(&d, "detail");
    assert_eq!((&pasted[0].content, &pasted[1].content), (&from[0].content, &from[1].content));
    // Both step aside by as much, up from the band's bottom together.
    let shift = |to: &[Element], i: usize| (to[i].x_mm - from[i].x_mm, to[i].y_mm - from[i].y_mm);
    assert_eq!(shift(&pasted, 0), shift(&pasted, 1));
    assert_eq!(shift(&pasted, 0).0, 2.0);
    assert!(pasted[1].y_mm + pasted[1].height_mm <= 12.0, "{pasted:?}");
    assert_eq!(d.selection(), vec![("detail".to_owned(), count), ("detail".to_owned(), count + 1)], "the copies are selected");
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Paste elements"));
    d.undo();
    assert_eq!(d.session().report, start, "one step");
    // Copied from one band, they all go into the selected one.
    d.apply(Event::SelectBand("report_footer".into()));
    d.paste(None);
    assert_eq!(d.selection().iter().filter(|(b, _)| b == "report_footer").count(), 2);
    d.undo();
    // Cut, then brought back.
    d.apply(Event::SelectMany { items: two("detail"), add: false });
    assert!(d.cut_selected().is_some());
    assert_eq!(d.session().report.detail.elements, start.detail.elements[2..]);
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Cut elements"));
    d.undo();
    // From several bands, each goes back into its own, whatever is selected.
    let items = vec![("detail".to_owned(), 0), ("report_footer".to_owned(), 0)];
    d.apply(Event::SelectMany { items: items.clone(), add: false });
    let both = d.copy_selected().unwrap_or_default();
    d.apply(Event::SelectBand("page_header".into()));
    d.paste(None);
    let bands = |d: &Designer| d.selection().into_iter().map(|(b, _)| b).collect::<Vec<_>>();
    assert_eq!(bands(&d), ["detail", "report_footer"]);
    d.undo();
    d.apply(Event::SelectMany { items, add: false });
    d.duplicate_selected();
    assert_eq!(bands(&d), ["detail", "report_footer"]);
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Duplicate elements"));
    // Another window: pasted where they were written; a band it doesn't have gives way to the detail.
    let mut other = Designer::new(Session::default(), Box::new(NoDialogs));
    other.session.report.detail.height_mm = 12.0;
    other.paste(Some(&text));
    let there = last_two(&other, "detail");
    assert_eq!((shift(&there, 0), shift(&there, 1)), ((0.0, 0.0), (0.0, 0.0)));
    other.paste(Some(&both.replace("report_footer", "groups[7].footer")));
    assert_eq!(bands(&other), ["detail", "detail"], "{}", other.status());
    // Into a new report, whose bands have no height: they keep their places and the band grows to
    // hold them, in the same step.
    let mut new = Designer::new(Session::default(), Box::new(NoDialogs));
    let empty = new.session().report.clone();
    assert_eq!(empty.detail.height_mm, 0.0);
    new.paste(Some(&text));
    let there = last_two(&new, "detail");
    assert_eq!((shift(&there, 0), shift(&there, 1)), ((0.0, 0.0), (0.0, 0.0)));
    assert_eq!(new.session().report.detail.height_mm, there[1].y_mm + there[1].height_mm);
    new.undo();
    assert_eq!(new.session().report, empty);
}

#[test]
fn the_arrow_keys_move_the_selected_element_on_the_grid() {
    use crate::nudge::step;
    use egui::{Key, Modifiers};
    assert_eq!(step(Key::ArrowRight, Modifiers::NONE), Some((0.5, 0.0)));
    assert_eq!(step(Key::ArrowUp, Modifiers::SHIFT), Some((0.0, -5.0)));
    assert_eq!(step(Key::ArrowLeft, Modifiers::COMMAND), None, "Ctrl+arrow is left to the window");
    assert_eq!(step(Key::A, Modifiers::NONE), None);
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    // Nothing selected: nothing moves, no step.
    let steps = d.menu_steps();
    d.nudge_selected(1.0, 1.0);
    assert_eq!(d.menu_steps(), steps);
    d.selected = Some(("detail".into(), 0));
    let Some(el) = d.session().report.detail.elements.first().cloned() else { panic!("the sample has a detail") };
    d.nudge_selected(5.0, 0.5);
    assert_eq!(d.session().report.detail.elements.first().map(|e| (e.x_mm, e.y_mm)), Some((el.x_mm + 5.0, el.y_mm + 0.5)));
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Move element"));
    // Against the band's top and left edges it stops, and a move that changes nothing is no step.
    d.nudge_selected(-1_000.0, -1_000.0);
    assert_eq!(d.session().report.detail.elements.first().map(|e| (e.x_mm, e.y_mm)), Some((0.0, 0.0)));
    d.undo();
    d.nudge_selected(-0.5, -0.5);
    d.nudge_selected(-0.5, -0.5);
    d.undo();
    assert_eq!(d.session().report.detail.elements.first().map(|e| (e.x_mm, e.y_mm)), Some((el.x_mm + 4.5, el.y_mm)));
}

#[test]
fn an_element_clicked_on_the_canvas_then_moved_with_the_arrows() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame_with(&ctx, &mut d, vec![]);
    }
    let Some(band) = d.canvas.band_rects.iter().find(|(n, _)| n == "detail").map(|(_, r)| *r) else { panic!("drawn") };
    let Some(el) = d.session().report.detail.elements.last().cloned() else { panic!("the sample has a detail") };
    // A click in the middle of the last detail element selects it.
    let at = band.min + egui::vec2(((el.x_mm + el.width_mm / 2.0) * 3.5) as f32, ((el.y_mm + el.height_mm / 2.0) * 3.5) as f32);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame_with(&ctx, &mut d, vec![egui::Event::PointerMoved(at)]);
    frame_with(&ctx, &mut d, vec![press(true)]);
    frame_with(&ctx, &mut d, vec![press(false)]);
    let last = d.session().report.detail.elements.len() - 1;
    assert_eq!(d.selected, Some(("detail".into(), last)));
    let key = |key, modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    let zoom = d.zoom;
    // Three presses to the left, one Shift+down, each in its own frame (focus may move between them).
    for _ in 0..3 {
        frame_with(&ctx, &mut d, vec![key(egui::Key::ArrowLeft, egui::Modifiers::NONE)]);
    }
    frame_with(&ctx, &mut d, vec![key(egui::Key::ArrowDown, egui::Modifiers::SHIFT)]);
    assert_eq!(d.session().report.detail.elements.get(last).map(|e| (e.x_mm, e.y_mm)), Some((el.x_mm - 1.5, el.y_mm + 5.0)));
    assert_eq!(d.zoom, zoom, "no other widget took the arrows");
    // While a text box has the keyboard, the arrows are its own.
    let mut text = String::from("abc");
    let input = |events| egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 900.0))),
        events,
        ..Default::default()
    };
    let id = egui::Id::unique("typing");
    for events in [vec![], vec![key(egui::Key::ArrowLeft, egui::Modifiers::NONE)]] {
        let mut out = ctx.run_ui(input(events), |ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut text).id(id));
            r.request_focus();
            d.ui(ui);
        });
        out.textures_delta.clear();
    }
    assert_eq!(d.session().report.detail.elements.get(last).map(|e| e.x_mm), Some(el.x_mm - 1.5));
}

#[test]
fn the_language_chosen_in_the_view_menu_is_kept_for_the_next_start() {
    let mut settings = reportcraft_connections::Connections::in_memory();
    assert!(settings.set_language(Some("de")).is_ok());
    let mut d = Designer::new(Session::with_saved_connections(settings), Box::new(NoDialogs));
    // At start, the one chosen last time.
    d.use_saved_language();
    assert_eq!(d.saved_language.as_deref(), Some("de"));
    // Chosen from the menu: kept in the settings at once.
    d.choose_language(Some("fr"));
    assert_eq!(d.session().saved_language().as_deref(), Some("fr"));
    assert_eq!(d.saved_language.as_deref(), Some("fr"));
    // Back to the system's: nothing kept.
    d.choose_language(None);
    assert_eq!(d.session().saved_language(), None);
    assert_eq!(d.saved_language, None);
    // A code the settings refuse says why and changes nothing.
    d.choose_language(Some("fr\nx = 1"));
    assert!(d.status().contains("not a language code"), "{}", d.status());
    assert_eq!(d.session().saved_language(), None);
    crate::set_language("en");
}

#[test]
fn several_elements_are_selected_moved_nudged_and_deleted_together() {
    use crate::canvas::Event;
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let detail = d.session().report.detail.elements.clone();
    let footer = d.session().report.report_footer.elements.clone();
    // A click, then Shift+click in another band: both selected, the last one the panel's.
    d.apply(Event::Select { band: "detail".into(), index: 0, add: false });
    d.apply(Event::Select { band: "report_footer".into(), index: 0, add: true });
    assert_eq!(d.selection(), vec![("detail".to_owned(), 0), ("report_footer".to_owned(), 0)]);
    assert_eq!(d.selected, Some(("report_footer".into(), 0)));
    // Dragged together: each moves in its own band, one undo step, still both selected.
    d.apply(Event::MoveMany { dx_mm: 2.0, dy_mm: 0.5 });
    assert_eq!(d.session().report.detail.elements[0].x_mm, detail[0].x_mm + 2.0);
    assert_eq!(d.session().report.report_footer.elements[0].y_mm, footer[0].y_mm + 0.5);
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Move elements"));
    assert_eq!(d.selection().len(), 2, "the selection stays");
    // The arrows move them all.
    d.nudge_selected(0.5, 0.0);
    assert_eq!(d.session().report.detail.elements[0].x_mm, detail[0].x_mm + 2.5);
    assert_eq!(d.session().report.report_footer.elements[0].x_mm, footer[0].x_mm + 2.5);
    assert_eq!(d.session().report.report_footer.elements[0].y_mm, footer[0].y_mm + 0.5, "moved down once, by the drag");
    d.undo();
    d.undo();
    assert_eq!((&d.session().report.detail.elements, &d.session().report.report_footer.elements), (&detail, &footer));
    // An edit elsewhere (undo) may have moved indexes: the selection is back to one.
    assert_eq!(d.selection().len(), 1);
    // Shift+click on a selected one takes it out.
    d.apply(Event::SelectMany { items: vec![("detail".into(), 0), ("detail".into(), 1), ("detail".into(), 2)], add: false });
    d.apply(Event::Select { band: "detail".into(), index: 1, add: true });
    assert_eq!(d.selection(), vec![("detail".to_owned(), 0), ("detail".to_owned(), 2)]);
    // Delete removes both in one step.
    d.delete_selected();
    assert_eq!(d.session().report.detail.elements.len(), detail.len() - 2);
    assert_eq!(d.session().report.detail.elements.first(), detail.get(1));
    assert!(d.selection().is_empty());
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Delete elements"));
    d.undo();
    // A click on the canvas outside every element clears the selection.
    d.apply(Event::SelectMany { items: vec![("detail".into(), 0), ("detail".into(), 1)], add: false });
    d.apply(Event::ClearSelection);
    assert!(d.selection().is_empty() && d.selected_band.is_none());
}

#[test]
fn the_selection_lines_up_and_spaces_out_in_one_step_and_stays_selected() {
    use crate::canvas::Event;
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let items = vec![("detail".to_owned(), 0), ("detail".to_owned(), 1), ("report_footer".to_owned(), 0)];
    let lefts = |d: &Designer| items.iter().map(|(band, index)| d.element(band, *index).map(|e| e.x_mm)).collect::<Vec<_>>();
    assert!(lefts(&d).windows(2).any(|w| w[0] != w[1]), "the sample's elements start apart: {:?}", lefts(&d));
    d.apply(Event::SelectMany { items: items.clone(), add: false });
    d.arrange_selection("report.alignElements", ("edge", "left"));
    assert!(lefts(&d).windows(2).all(|w| w[0] == w[1]), "{:?}", lefts(&d));
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Align elements"));
    assert_eq!(d.selection(), items, "the selection stays");
    // Spaced out from where they were (lined up on one edge, they have no room to spread).
    d.undo();
    d.apply(Event::SelectMany { items: items.clone(), add: false });
    d.arrange_selection("report.distributeElements", ("axis", "horizontal"));
    assert_eq!(d.menu_steps().0.as_deref(), Some("Undo Space elements evenly"));
    assert_eq!(d.selection(), items);
}

#[test]
fn with_the_mouse_a_rectangle_selects_and_a_drag_moves_the_selection() {
    let mut d = Designer::new(Session::default(), Box::new(NoDialogs));
    d.open_sample("rentals");
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame_with(&ctx, &mut d, vec![]);
    }
    let rect = |d: &Designer, name: &str| d.canvas.band_rects.iter().find(|(n, _)| n == name).map(|(_, r)| *r);
    let Some(detail) = rect(&d, "detail") else { panic!("drawn") };
    let before = d.session().report.detail.elements.clone();
    // A rectangle from right of every element (past the band, on the canvas's background) back over
    // the detail band's middle: it touches the detail elements right of that point only.
    let mid_mm = 100.0_f64;
    let from = egui::pos2(detail.right() + 1.0, detail.top() - 3.0);
    let to = egui::pos2(detail.left() + (mid_mm * 3.5) as f32, detail.bottom() - 1.0);
    pointer(&ctx, &mut d, from, to);
    let wanted: Vec<(String, usize)> =
        before.iter().enumerate().filter(|(_, e)| e.x_mm + e.width_mm > mid_mm).map(|(i, _)| ("detail".to_owned(), i)).collect();
    assert!(wanted.len() >= 2, "{before:?}");
    let mut got = d.selection();
    got.sort();
    assert_eq!(got, wanted);
    // One of them dragged 7 px right: all of them move 2 mm, the others stay.
    let Some(first) = before.get(wanted[0].1) else { panic!("there") };
    let at = detail.min + egui::vec2(((first.x_mm + first.width_mm / 2.0) * 3.5) as f32, ((first.y_mm + first.height_mm / 2.0) * 3.5) as f32);
    pointer(&ctx, &mut d, at, at + egui::vec2(7.0, 0.0));
    for (i, (el, was)) in d.session().report.detail.elements.iter().zip(&before).enumerate() {
        let moved = wanted.iter().any(|(_, k)| *k == i);
        assert_eq!(el.x_mm, if moved { was.x_mm + 2.0 } else { was.x_mm }, "element {i}");
    }
    assert_eq!(d.selection().len(), wanted.len(), "still selected");
    // A click on the background (in the report header, right of its elements) clears it.
    let Some(top) = rect(&d, "report_header") else { panic!("drawn") };
    let right = d.session().report.report_header.elements.iter().map(|e| e.x_mm + e.width_mm).fold(0.0_f64, f64::max);
    let blank = egui::pos2(top.left() + ((right + 5.0) * 3.5) as f32, top.center().y);
    assert!(blank.x < top.right(), "room right of the header's elements");
    let press = |pressed| egui::Event::PointerButton { pos: blank, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    frame_with(&ctx, &mut d, vec![egui::Event::PointerMoved(blank)]);
    frame_with(&ctx, &mut d, vec![press(true)]);
    frame_with(&ctx, &mut d, vec![press(false)]);
    assert!(d.selection().is_empty());
}
