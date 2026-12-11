//! The properties panel: editors for the selected element, the selected band or the report. An
//! editor works on a copy and says when an edit is finished (focus left, drag stopped, a choice
//! made), so the designer sends one command per edit rather than one per frame.

use egui::{Response, Ui};
use reportcraft_model::{AggregateFn, Align, Band, Color, Content, DateNumber, Element, Format, TextCase};

/// Whether an edit made through `r` is finished and should be applied.
pub(crate) fn finished(r: &Response) -> bool {
    r.lost_focus() || r.drag_stopped() || (r.changed() && !r.has_focus() && !r.dragged())
}

/// The kinds of content the panel can switch between, with a starting value for each.
const KINDS: &[&str] = &[
    "Text",
    "Field",
    "Formula",
    "Total",
    "Parameter",
    "Page number",
    "Line",
    "Box",
    "Image",
    "Chart",
    "KPI tile",
    "Filter control",
    "Cross-tab",
    "Barcode",
];

pub(crate) fn kind_of(c: &Content) -> &'static str {
    match c {
        Content::Text { .. } => "Text",
        Content::Field { .. } => "Field",
        Content::Formula { .. } => "Formula",
        Content::Aggregate { .. } => "Total",
        Content::Parameter { .. } => "Parameter",
        Content::PageNumber => "Page number",
        Content::Line { .. } => "Line",
        Content::Rect { .. } => "Box",
        Content::RefreshedAt => "Refreshed at",
        Content::PrintedAt => "Printed at",
        Content::Barcode { .. } => "Barcode",
        Content::Image { .. } => "Image",
        Content::Subreport { .. } => "Subreport",
        Content::Chart { .. } => "Chart",
        Content::Kpi { .. } => "KPI tile",
        Content::Slicer { .. } => "Filter control",
        Content::Crosstab { .. } => "Cross-tab",
    }
}

/// The content of a kind, keeping the field or text it had when that makes sense.
pub(crate) fn content_of(kind: &str, from: &Content, first_field: &str) -> Content {
    let field = match from {
        Content::Field { field } | Content::Aggregate { field, .. } => field.clone(),
        _ => first_field.to_owned(),
    };
    match kind {
        "Text" => Content::Text { text: crate::canvas::label(from) },
        "Field" => Content::Field { field },
        "Formula" => Content::Formula {
            expression: match from {
                Content::Field { field } => format!("[{field}]"),
                Content::Formula { expression } => expression.clone(),
                // A formula must parse: start from the first field, or a number.
                _ if !first_field.is_empty() => format!("[{first_field}]"),
                _ => "0".to_owned(),
            },
        },
        "Total" => Content::Aggregate { function: AggregateFn::Sum, field },
        "Parameter" => Content::Parameter { name: String::new() },
        "Page number" => Content::PageNumber,
        "Line" => Content::Line { thickness_mm: 0.3, color: "#000000".into() },
        "Box" => Content::Rect { border_mm: 0.3, border_color: "#000000".into(), fill: None },
        "Cross-tab" => Content::Crosstab {
            rows: first_field.to_owned(),
            columns: first_field.to_owned(),
            value: field,
            function: AggregateFn::Sum,
            totals: true,
            more_values: Vec::new(),
        },
        "Barcode" => Content::Barcode {
            symbology: reportcraft_model::Symbology::Code128,
            field: Some(field.clone()),
            text: None,
            show_text: true,
            ec_level: reportcraft_model::EcLevel::M,
            check: false,
        },
        "Image" => Content::Image { data: None, field: Some(field), fit: reportcraft_model::ImageFit::Contain, anchor: None },
        // A slicer lists categories: the first field, as a chart's category.
        "Filter control" => Content::Slicer { field: first_field.to_owned(), label: None, display: reportcraft_model::SlicerDisplay::List },
        "KPI tile" => Content::Kpi { value: field, function: AggregateFn::Sum, label: None, target: None, lower_is_better: false, trend: None },
        "Chart" => Content::Chart {
            chart: reportcraft_model::ChartKind::Bar,
            category: first_field.to_owned(),
            value: field,
            function: AggregateFn::Sum,
            title: None,
            // Charts drawn in the designer get a value scale, as dashboards draw them.
            axis: true,
            hide_values: false,
            series: None,
            stacked: false,
            percent: false,
            more_values: Vec::new(),
            legend: None,
            line: None,
            x: None,
        },
        _ => from.clone(),
    }
}

/// A text box for an optional formula: empty means none.
fn optional_formula(ui: &mut Ui, label: &str, value: &mut Option<String>) -> bool {
    let mut text = value.clone().unwrap_or_default();
    let r = ui.horizontal(|ui| {
        ui.label(tl!(label));
        ui.add(egui::TextEdit::singleline(&mut text).code_editor().hint_text(tl!("formula, e.g. [amount] < 0")).desired_width(f32::INFINITY))
    });
    *value = (!text.trim().is_empty()).then_some(text);
    finished(&r.inner)
}

/// A checkbox and a colour button for an optional colour.
fn optional_colour(ui: &mut Ui, label: &str, value: &mut Option<Color>) -> bool {
    let mut on = value.is_some();
    let mut rgb = value.map_or([0, 0, 0], |c| [c.0, c.1, c.2]);
    let mut done = false;
    ui.horizontal(|ui| {
        done |= ui.checkbox(&mut on, tl!(label)).changed();
        if on {
            let r = ui.color_edit_button_srgb(&mut rgb);
            done |= r.changed() && !r.dragged();
            done |= r.drag_stopped();
        }
    });
    *value = on.then_some(Color(rgb[0], rgb[1], rgb[2]));
    done
}

fn length(ui: &mut Ui, label: &str, value: &mut f64) -> bool {
    ui.label(tl!(label));
    finished(&ui.add(egui::DragValue::new(value).speed(0.5).range(0.0..=5000.0).suffix(" mm")))
}

/// The element editor (`locale`: the report's, for the defaults a format shows); `true` when an
/// edit is finished.
/// The named datasets a subreport can read, with their columns.
pub(crate) type DatasetColumns = [(String, Vec<String>)];

pub(crate) fn element(ui: &mut Ui, el: &mut Element, fields: &[String], datasets: &DatasetColumns, locale: &str) -> bool {
    let mut done = false;
    egui::Grid::new("geometry").num_columns(8).show(ui, |ui| {
        done |= length(ui, "x", &mut el.x_mm);
        done |= length(ui, "y", &mut el.y_mm);
        done |= length(ui, "width", &mut el.width_mm);
        done |= length(ui, "height", &mut el.height_mm);
        ui.end_row();
    });
    done |= content(ui, &mut el.content, fields, (datasets, locale));
    if !matches!(el.content, Content::Line { .. } | Content::Rect { .. } | Content::Image { .. }) {
        done |= style(ui, el);
        let grows = if matches!(el.content, Content::Crosstab { .. }) {
            tl!("every line, past its box: on the next page when they don't fit, under the headings again; what lies below follows")
        } else {
            tl!("text too wide wraps onto more lines; what lies below moves down")
        };
        done |= ui.checkbox(&mut el.can_grow, tl!("can grow")).on_hover_text(grows).changed();
        done |= format(ui, "Format", &mut el.format, locale);
        done |= optional_formula(ui, "Colour formula", &mut el.color_formula);
        done |= optional_formula(ui, "Background formula", &mut el.background_formula);
        done |= optional_formula(ui, "Bold if", &mut el.bold_if);
    }
    done |= optional_formula(ui, "Show only if", &mut el.visible_if);
    done
}

fn content(ui: &mut Ui, c: &mut Content, fields: &[String], (datasets, locale): (&DatasetColumns, &str)) -> bool {
    let mut done = false;
    let current = kind_of(c);
    let first = fields.first().map_or("", String::as_str);
    ui.horizontal(|ui| {
        ui.label(tl!("Shows"));
        egui::ComboBox::from_id_salt("kind").selected_text(tl!(current)).show_ui(ui, |ui| {
            for k in KINDS {
                if ui.selectable_label(*k == current, tl!(k)).clicked() && *k != current {
                    *c = content_of(k, c, first);
                    done = true;
                }
            }
        });
    });
    let field_combo = |ui: &mut Ui, id: &str, field: &mut String| field_pick(ui, id, field, fields);
    match c {
        Content::Text { text } => done |= finished(&ui.text_edit_singleline(text)),
        Content::Field { field } => done |= ui.horizontal(|ui| field_combo(ui, "field", field)).inner,
        Content::Formula { expression } => {
            done |= finished(&ui.add(egui::TextEdit::multiline(expression).code_editor().desired_rows(2).desired_width(f32::INFINITY)));
        }
        Content::Aggregate { function, field } => {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("function").selected_text(crate::canvas::aggregate_name(*function)).show_ui(ui, |ui| {
                    for f in [AggregateFn::Sum, AggregateFn::Count, AggregateFn::Avg, AggregateFn::Min, AggregateFn::Max] {
                        done |= ui.selectable_value(function, f, crate::canvas::aggregate_name(f)).clicked();
                    }
                });
                ui.label(tl!("of"));
                done |= field_combo(ui, "aggregate field", field);
            });
        }
        Content::Parameter { name } => done |= finished(&ui.text_edit_singleline(name)),
        Content::Barcode { symbology, field, text, show_text, ec_level, check } => {
            use reportcraft_model::{EcLevel, Symbology};
            ui.horizontal_wrapped(|ui| {
                for (s, label) in [
                    (Symbology::Code128, "Code 128"),
                    (Symbology::Code39, "Code 39"),
                    (Symbology::Ean13, "EAN-13"),
                    (Symbology::Ean8, "EAN-8"),
                    (Symbology::UpcA, "UPC-A"),
                    (Symbology::UpcE, "UPC-E"),
                    (Symbology::Qr, "QR code"),
                ] {
                    done |= ui.radio_value(symbology, s, label).changed();
                }
            });
            ui.horizontal(|ui| {
                let mut from_field = field.is_some();
                let a = ui.radio_value(&mut from_field, true, tl!("from a field")).changed();
                let b = ui.radio_value(&mut from_field, false, tl!("fixed text")).changed();
                done |= a || b;
                match (from_field, field.is_some()) {
                    (true, false) => {
                        *field = Some(first.to_owned());
                        *text = None;
                    }
                    (false, true) => {
                        *field = None;
                        *text = Some(String::new());
                    }
                    _ => {}
                }
                if let Some(f) = field.as_mut() {
                    done |= field_combo(ui, "barcode field", f);
                }
                if let Some(t) = text.as_mut() {
                    done |= finished(&ui.text_edit_singleline(t));
                }
            });
            ui.horizontal(|ui| {
                if *symbology == Symbology::Qr {
                    ui.label(tl!("error correction"));
                    for (l, label) in [(EcLevel::L, "L"), (EcLevel::M, "M"), (EcLevel::Q, "Q"), (EcLevel::H, "H")] {
                        done |= ui.radio_value(ec_level, l, label).changed();
                    }
                } else {
                    done |= ui.checkbox(show_text, tl!("show the text")).changed();
                    if *symbology == Symbology::Code39 {
                        done |= ui.checkbox(check, tl!("check character")).changed();
                    }
                }
            });
        }
        Content::Image { data, field, fit, anchor } => {
            use reportcraft_model::ImageFit;
            ui.horizontal(|ui| {
                let mut from_field = field.is_some();
                let a = ui.radio_value(&mut from_field, false, tl!("embedded picture")).changed();
                let b = ui.radio_value(&mut from_field, true, tl!("from a field")).changed();
                if a || b {
                    // Switching to embedded keeps the element as it is until a picture is chosen.
                    match (from_field, field.is_some()) {
                        (true, false) => {
                            *field = Some(first.to_owned());
                            *data = None;
                            done = true;
                        }
                        (false, true) => request_picture(ui.ctx()),
                        _ => {}
                    }
                }
                if let Some(f) = field.as_mut() {
                    done |= field_combo(ui, "image field", f);
                }
            });
            if field.is_none() {
                ui.horizontal(|ui| {
                    match data.as_ref().map(reportcraft_core::image::Picture::of) {
                        Some(Ok(p)) => {
                            ui.label(tf!("{w} × {h} px, {kb} KB", w = p.width_px, h = p.height_px, kb = p.data.0.len().div_ceil(1024)));
                        }
                        _ => {
                            ui.label(tl!("no picture yet"));
                        }
                    }
                    if ui.button(tl!("Choose a picture…")).clicked() {
                        request_picture(ui.ctx());
                    }
                });
            }
            ui.horizontal_wrapped(|ui| {
                done |= ui.radio_value(fit, ImageFit::Contain, tl!("keep proportions")).changed();
                done |= ui.radio_value(fit, ImageFit::Cover, tl!("fill the box (cropped)")).changed();
                done |= ui.radio_value(fit, ImageFit::Stretch, tl!("stretch to the box")).changed();
            });
            if *fit != ImageFit::Stretch {
                use reportcraft_model::ImageAnchor;
                ui.horizontal_wrapped(|ui| {
                    ui.label(tl!("Position"));
                    for (a, label) in
                        [(ImageAnchor::Start, tl!("left or top")), (ImageAnchor::Center, tl!("centre")), (ImageAnchor::End, tl!("right or bottom"))]
                    {
                        if ui.radio(anchor.unwrap_or_default() == a, label).clicked() {
                            *anchor = (a != ImageAnchor::Center).then_some(a);
                            done = true;
                        }
                    }
                });
            }
        }
        Content::Crosstab { rows, columns, value, function, totals, more_values } => {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("crosstab function").selected_text(crate::canvas::aggregate_name(*function)).show_ui(ui, |ui| {
                    for f in [AggregateFn::Sum, AggregateFn::Count, AggregateFn::Avg, AggregateFn::Min, AggregateFn::Max] {
                        done |= ui.selectable_value(function, f, crate::canvas::aggregate_name(f)).clicked();
                    }
                });
                ui.label(tl!("of"));
                done |= field_combo(ui, "crosstab value", value);
            });
            ui.horizontal(|ui| {
                ui.label(tl!("rows"));
                done |= field_combo(ui, "crosstab rows", rows);
                ui.label(tl!("columns"));
                done |= field_combo(ui, "crosstab columns", columns);
                done |= ui.checkbox(totals, tl!("totals")).changed();
            });
            done |= crosstab_values(ui, more_values, fields, locale);
        }
        Content::Slicer { field, label, display } => {
            ui.horizontal(|ui| {
                ui.label(tl!("values of"));
                done |= field_combo(ui, "slicer field", field);
                done |= slicer_display(ui, display);
            });
            let mut t = label.clone().unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(tl!("Caption"));
                done |= finished(&ui.text_edit_singleline(&mut t));
            });
            *label = (!t.is_empty()).then_some(t);
        }
        Content::Kpi { value, function, label, target, lower_is_better, trend } => {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("kpi function").selected_text(crate::canvas::aggregate_name(*function)).show_ui(ui, |ui| {
                    for f in [AggregateFn::Sum, AggregateFn::Count, AggregateFn::Avg, AggregateFn::Min, AggregateFn::Max] {
                        done |= ui.selectable_value(function, f, crate::canvas::aggregate_name(f)).clicked();
                    }
                });
                ui.label(tl!("of"));
                done |= field_combo(ui, "kpi value", value);
            });
            let mut t = label.clone().unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(tl!("Caption"));
                done |= finished(&ui.text_edit_singleline(&mut t));
            });
            *label = (!t.is_empty()).then_some(t);
            done |= kpi_target(ui, target, lower_is_better);
            done |= kpi_trend(ui, trend, fields);
        }
        Content::Chart { .. } => done |= chart(ui, c, fields, locale),
        Content::Line { thickness_mm, color } => {
            ui.horizontal(|ui| {
                ui.label(tl!("thickness"));
                done |= finished(&ui.add(egui::DragValue::new(thickness_mm).speed(0.1).range(0.0..=50.0).suffix(" mm")));
                done |= colour_text(ui, color);
            });
        }
        Content::Rect { border_mm, border_color, fill } => {
            ui.horizontal(|ui| {
                ui.label(tl!("border"));
                done |= finished(&ui.add(egui::DragValue::new(border_mm).speed(0.1).range(0.0..=50.0).suffix(" mm")));
                done |= colour_text(ui, border_color);
                let mut filled = fill.clone().and_then(|f| Color::parse(&f));
                done |= optional_colour(ui, "fill", &mut filled);
                *fill = filled.map(|c| c.to_string());
            });
        }
        Content::Subreport { report, dataset, links, hide_when_empty, repeat_header, results } => {
            done |= subreport(ui, (dataset, links), (hide_when_empty, repeat_header), fields, datasets);
            done |= subreport_results(ui, results, (dataset, &report.formulas), datasets);
        }
        _ => {}
    }
    done
}

/// A value a chart totals beside its own (its line on the right scale, a scatter's value
/// across): its field (none: no such value), how it is totalled (as the chart, by default) and
/// its format; `labels` are the row's, the combos' id and the format's.
fn chart_value(
    ui: &mut Ui,
    (label, id, format_label): (&str, &str, &str),
    line: &mut Option<Box<reportcraft_model::ChartValue>>,
    fields: &[String],
    locale: &str,
) -> bool {
    let mut done = false;
    ui.horizontal(|ui| {
        ui.label(tl!(label));
        let shown = line.as_ref().map_or_else(|| tl!("none").to_owned(), |l| l.value.clone());
        egui::ComboBox::from_id_salt(id.to_owned()).selected_text(shown).show_ui(ui, |ui| {
            if ui.selectable_label(line.is_none(), tl!("none")).clicked() && line.is_some() {
                *line = None;
                done = true;
            }
            for f in fields {
                if ui.selectable_label(line.as_ref().is_some_and(|l| &l.value == f), f).clicked() {
                    match line {
                        Some(l) => l.value.clone_from(f),
                        None => *line = Some(Box::new(reportcraft_model::ChartValue { value: f.clone(), function: None, format: None })),
                    }
                    done = true;
                }
            }
        });
        if let Some(l) = line.as_mut() {
            let name = |f: Option<AggregateFn>| f.map_or_else(|| tl!("auto").to_owned(), |f| crate::canvas::aggregate_name(f).to_owned());
            egui::ComboBox::from_id_salt(format!("{id} function")).selected_text(name(l.function)).show_ui(ui, |ui| {
                for f in
                    [None, Some(AggregateFn::Sum), Some(AggregateFn::Count), Some(AggregateFn::Avg), Some(AggregateFn::Min), Some(AggregateFn::Max)]
                {
                    done |= ui.selectable_value(&mut l.function, f, name(f)).clicked();
                }
            });
        }
    });
    if let Some(l) = line.as_mut() {
        done |= ui.push_id(format!("{id} format"), |ui| format(ui, format_label, &mut l.format, locale)).inner;
    }
    done
}

/// A cross-tab's more totals in each cell, one under the other: each with its field (none
/// removes it), its function and its format, as a chart's line; and a combo that adds one.
fn crosstab_values(ui: &mut Ui, more_values: &mut Vec<reportcraft_model::ChartValue>, fields: &[String], locale: &str) -> bool {
    let mut done = false;
    let mut removed = None;
    for (k, v) in more_values.iter_mut().enumerate() {
        let mut slot = Some(Box::new(v.clone()));
        if chart_value(ui, ("and", &format!("crosstab value {k}"), "its format"), &mut slot, fields, locale) {
            match slot {
                Some(changed) => *v = *changed,
                None => removed = Some(k),
            }
            done = true;
        }
    }
    if let Some(k) = removed.filter(|k| *k < more_values.len()) {
        more_values.remove(k);
    }
    if more_values.len() + 1 < reportcraft_model::MAX_CROSSTAB_VALUES {
        ui.horizontal(|ui| {
            ui.label(tl!("more values"));
            egui::ComboBox::from_id_salt("crosstab add value").selected_text("+").show_ui(ui, |ui| {
                for f in fields {
                    if ui.selectable_label(false, f).clicked() {
                        more_values.push(reportcraft_model::ChartValue { value: f.clone(), function: None, format: None });
                        done = true;
                    }
                }
            });
        });
    }
    done
}

/// A KPI tile's target: none, a number, or a formula worked out over the tile's rows
/// (`SUM([budget])`, `PARAM("goal")`); and whether lower is better.
fn kpi_target(ui: &mut Ui, target: &mut Option<reportcraft_model::Target>, lower_is_better: &mut bool) -> bool {
    use reportcraft_model::Target;
    let mut done = false;
    ui.horizontal(|ui| {
        ui.label(tl!("target"));
        let kind = |t: &Option<Target>| match t {
            None => tl!("none"),
            Some(Target::Value(_)) => tl!("number"),
            Some(Target::Formula(_)) => tl!("formula"),
        };
        egui::ComboBox::from_id_salt("kpi target").selected_text(kind(target)).show_ui(ui, |ui| {
            for choice in [None, Some(Target::Value(0.0)), Some(Target::Formula(String::new()))] {
                let same = matches!(
                    (&*target, &choice),
                    (None, None) | (Some(Target::Value(_)), Some(Target::Value(_))) | (Some(Target::Formula(_)), Some(Target::Formula(_)))
                );
                if ui.selectable_label(same, kind(&choice)).clicked() && !same {
                    *target = choice;
                    done = true;
                }
            }
        });
        match target {
            Some(Target::Value(t)) => done |= finished(&ui.add(egui::DragValue::new(t).speed(1.0))),
            Some(Target::Formula(f)) => {
                let hint = "SUM([budget]), PARAM(\"goal\")";
                done |= finished(&ui.add(egui::TextEdit::singleline(f).hint_text(hint).desired_width(180.0)));
            }
            None => {}
        }
        if target.is_some() {
            done |= ui.checkbox(lower_is_better, tl!("lower is better")).changed();
        }
    });
    done
}

/// A KPI tile's trend: none, or a date field and the periods it is totalled by.
/// How a slicer shows its values: a list, a drop-down or a range.
fn slicer_display(ui: &mut Ui, display: &mut reportcraft_model::SlicerDisplay) -> bool {
    use reportcraft_model::SlicerDisplay;
    let name = |d: SlicerDisplay| match d {
        SlicerDisplay::List => tl!("list"),
        SlicerDisplay::Dropdown => tl!("drop-down"),
        SlicerDisplay::Range => tl!("range"),
    };
    let mut done = false;
    ui.label(tl!("shown as"));
    egui::ComboBox::from_id_salt("slicer display").selected_text(name(*display)).show_ui(ui, |ui| {
        for d in [SlicerDisplay::List, SlicerDisplay::Dropdown, SlicerDisplay::Range] {
            done |= ui.selectable_value(display, d, name(d)).clicked();
        }
    });
    done
}

fn kpi_trend(ui: &mut Ui, trend: &mut Option<reportcraft_model::Trend>, fields: &[String]) -> bool {
    use reportcraft_model::{Period, Trend};
    let mut done = false;
    ui.horizontal(|ui| {
        ui.label(tl!("trend"));
        let shown = trend.as_ref().map_or_else(|| tl!("none").to_owned(), |t| t.date.clone());
        egui::ComboBox::from_id_salt("kpi trend").selected_text(shown).show_ui(ui, |ui| {
            if ui.selectable_label(trend.is_none(), tl!("none")).clicked() && trend.is_some() {
                *trend = None;
                done = true;
            }
            for f in fields {
                if ui.selectable_label(trend.as_ref().is_some_and(|t| &t.date == f), f).clicked() {
                    match trend {
                        Some(t) => t.date.clone_from(f),
                        None => *trend = Some(Trend { date: f.clone(), period: Period::Month }),
                    }
                    done = true;
                }
            }
        });
        if let Some(t) = trend.as_mut() {
            let name = |p: Period| match p {
                Period::Day => tl!("day"),
                Period::Week => tl!("week"),
                Period::Month => tl!("month"),
                Period::Quarter => tl!("quarter"),
                Period::Year => tl!("year"),
            };
            egui::ComboBox::from_id_salt("kpi period").selected_text(name(t.period)).show_ui(ui, |ui| {
                for p in [Period::Day, Period::Week, Period::Month, Period::Quarter, Period::Year] {
                    done |= ui.selectable_value(&mut t.period, p, name(p)).clicked();
                }
            });
        }
    });
    done
}

/// More fields totalled beside a chart's value, each a series (sales and costs): a combo for
/// each with a button that removes it, and one that adds another.
fn more_values_row(ui: &mut Ui, more_values: &mut Vec<String>, fields: &[String]) -> bool {
    let mut done = false;
    ui.horizontal(|ui| {
        ui.label(tl!("more values"));
        let mut removed = None;
        for (k, f) in more_values.iter_mut().enumerate() {
            done |= field_pick(ui, &format!("chart value {k}"), f, fields);
            if ui.button("×").on_hover_text(tl!("Remove")).clicked() {
                removed = Some(k);
            }
        }
        if let Some(k) = removed.filter(|k| *k < more_values.len()) {
            more_values.remove(k);
            done = true;
        }
        egui::ComboBox::from_id_salt("chart add value").selected_text("+").show_ui(ui, |ui| {
            for f in fields {
                if ui.selectable_label(false, f).clicked() {
                    more_values.push(f.clone());
                    done = true;
                }
            }
        });
    });
    done
}

/// A combo of `fields` choosing `field`; whether one was chosen.
fn field_pick(ui: &mut Ui, id: &str, field: &mut String, fields: &[String]) -> bool {
    let mut chosen = false;
    egui::ComboBox::from_id_salt(id.to_owned()).selected_text(field.clone()).show_ui(ui, |ui| {
        for f in fields {
            chosen |= ui.selectable_value(field, f.clone(), f).clicked();
        }
    });
    chosen
}

/// A chart's rows: its kind, value, category and series, more values, a line on the right
/// scale, scale and labels, legend and title.
fn chart(ui: &mut Ui, c: &mut Content, fields: &[String], locale: &str) -> bool {
    let Content::Chart { chart, category, value, more_values, function, title, axis, hide_values, series, stacked, percent, legend, line, x } = c
    else {
        return false;
    };
    let mut done = false;
    let field_combo = |ui: &mut Ui, id: &str, field: &mut String| field_pick(ui, id, field, fields);
    ui.horizontal(|ui| {
        use reportcraft_model::ChartKind as K;
        for (k, label) in [(K::Bar, "bars"), (K::Line, "line"), (K::Pie, "pie"), (K::Scatter, "scatter")] {
            done |= ui.radio_value(chart, k, tl!(label)).changed();
        }
    });
    let scatter = *chart == reportcraft_model::ChartKind::Scatter;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("chart function").selected_text(crate::canvas::aggregate_name(*function)).show_ui(ui, |ui| {
            for f in [AggregateFn::Sum, AggregateFn::Count, AggregateFn::Avg, AggregateFn::Min, AggregateFn::Max] {
                done |= ui.selectable_value(function, f, crate::canvas::aggregate_name(f)).clicked();
            }
        });
        ui.label(tl!("of"));
        done |= field_combo(ui, "chart value", value);
        ui.label(tl!("by"));
        done |= field_combo(ui, "chart category", category);
    });
    if scatter {
        // The value across: the chart's value is up.
        done |= chart_value(ui, ("x axis", "chart x", "x format"), x, fields, locale);
    }
    if *chart != reportcraft_model::ChartKind::Pie {
        if !scatter {
            done |= more_values_row(ui, more_values, fields);
        }
        ui.horizontal(|ui| {
            // Several values are the series: no field splits them. A scatter's colour its points.
            if more_values.is_empty() || scatter {
                ui.label(tl!("series"));
                let shown = series.clone().unwrap_or_else(|| tl!("none").to_owned());
                egui::ComboBox::from_id_salt("chart series").selected_text(shown).show_ui(ui, |ui| {
                    done |= ui.selectable_value(series, None, tl!("none")).clicked();
                    for f in fields {
                        done |= ui.selectable_value(series, Some(f.clone()), f).clicked();
                    }
                });
            }
            if *chart == reportcraft_model::ChartKind::Bar && (series.is_some() || !more_values.is_empty()) {
                done |= ui.checkbox(stacked, tl!("stacked")).changed();
                if *stacked {
                    done |= ui.checkbox(percent, tl!("100 %")).changed();
                }
            }
        });
        ui.horizontal(|ui| {
            done |= ui.checkbox(axis, tl!("value scale")).changed();
            let mut labels = !*hide_values;
            if ui.checkbox(&mut labels, tl!("data labels")).changed() {
                *hide_values = !labels;
                done = true;
            }
        });
        if !scatter {
            done |= chart_value(ui, ("line, right scale", "chart line", "line format"), line, fields, locale);
        }
    }
    // A legend: a pie's categories, or the series and the line when there are some.
    if *chart == reportcraft_model::ChartKind::Pie || series.is_some() || (!scatter && (!more_values.is_empty() || line.is_some())) {
        use reportcraft_model::LegendPosition as At;
        let name = |at: Option<At>| match at {
            None => tl!("auto"),
            Some(At::Top) => tl!("top"),
            Some(At::Bottom) => tl!("bottom"),
            Some(At::Left) => tl!("left"),
            Some(At::Right) => tl!("right"),
            Some(At::Hidden) => tl!("hidden"),
        };
        ui.horizontal(|ui| {
            ui.label(tl!("legend"));
            egui::ComboBox::from_id_salt("chart legend").selected_text(name(*legend)).show_ui(ui, |ui| {
                for at in [None, Some(At::Top), Some(At::Bottom), Some(At::Left), Some(At::Right), Some(At::Hidden)] {
                    done |= ui.selectable_value(legend, at, name(at)).clicked();
                }
            });
        });
    }
    let mut t = title.clone().unwrap_or_default();
    ui.horizontal(|ui| {
        ui.label(tl!("Title"));
        done |= finished(&ui.text_edit_singleline(&mut t));
    });
    *title = (!t.is_empty()).then_some(t);
    done
}

/// A subreport's dataset, the links that pick its rows for the current row, and its options.
fn subreport(
    ui: &mut Ui,
    (dataset, links): (&mut String, &mut Vec<reportcraft_model::SubreportLink>),
    (hide_when_empty, repeat_header): (&mut bool, &mut bool),
    fields: &[String],
    datasets: &DatasetColumns,
) -> bool {
    let mut done = false;
    ui.horizontal(|ui| {
        ui.label(tl!("rows from"));
        let names: Vec<String> = datasets.iter().map(|(n, _)| n.clone()).collect();
        done |= pick(ui, "subreport dataset", dataset, &names);
    });
    let columns: &[String] = datasets.iter().find(|(n, _)| n == dataset).map_or(&[], |(_, c)| c.as_slice());
    let mut remove = None;
    for (i, link) in links.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label(tl!("where"));
            done |= pick(ui, &format!("link child {i}"), &mut link.child, columns);
            ui.label("=");
            done |= pick(ui, &format!("link parent {i}"), &mut link.parent, fields);
            if ui.small_button("×").on_hover_text(tl!("remove this link")).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        links.remove(i);
        done = true;
    }
    if ui.button(tl!("Add a link")).on_hover_text(tl!("keep only the rows matching the current row")).clicked() {
        let first = |f: &[String]| f.first().cloned().unwrap_or_default();
        links.push(reportcraft_model::SubreportLink { parent: first(fields), child: first(columns) });
        done = true;
    }
    ui.horizontal(|ui| {
        done |= ui.checkbox(hide_when_empty, tl!("hide when it has no rows")).changed();
        done |= ui
            .checkbox(repeat_header, tl!("titles on each page"))
            .on_hover_text(tl!("its report header again on each page it continues on"))
            .changed();
    });
    done
}

/// The totals a subreport hands its parent: one row each, `name = function(field)`, the field
/// among its dataset's columns and its own formulas.
fn subreport_results(
    ui: &mut Ui,
    results: &mut Vec<reportcraft_model::SubreportResult>,
    (dataset, formulas): (&str, &[reportcraft_model::FormulaField]),
    datasets: &DatasetColumns,
) -> bool {
    let mut done = false;
    let columns: Vec<String> = datasets
        .iter()
        .find(|(n, _)| n == dataset)
        .map_or(&[][..], |(_, c)| c.as_slice())
        .iter()
        .cloned()
        .chain(formulas.iter().map(|f| f.name.clone()))
        .collect();
    let mut remove = None;
    for (i, r) in results.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            done |= finished(&ui.add(egui::TextEdit::singleline(&mut r.name).desired_width(80.0)));
            ui.label("=");
            egui::ComboBox::from_id_salt(("result function", i)).selected_text(crate::canvas::aggregate_name(r.function)).show_ui(ui, |ui| {
                for f in [AggregateFn::Sum, AggregateFn::Count, AggregateFn::Avg, AggregateFn::Min, AggregateFn::Max] {
                    done |= ui.selectable_value(&mut r.function, f, crate::canvas::aggregate_name(f)).clicked();
                }
            });
            ui.label(tl!("of"));
            done |= pick(ui, &format!("result field {i}"), &mut r.field, &columns);
            if ui.small_button("×").on_hover_text(tl!("remove this result")).clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        results.remove(i);
        done = true;
    }
    let add =
        ui.button(tl!("Add a result")).on_hover_text(tl!("a total of its rows, as a field of the main report (its formulas and totals can use it)"));
    if add.clicked() {
        let stem: String = dataset.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
        let stem = if stem.starts_with(|c: char| c.is_alphabetic() || c == '_') { stem } else { format!("_{stem}") };
        let name =
            (1..).map(|n| if n == 1 { format!("{stem}_total") } else { format!("{stem}_total{n}") }).find(|n| !results.iter().any(|r| r.name == *n));
        let field = columns.first().cloned().unwrap_or_default();
        results.push(reportcraft_model::SubreportResult { name: name.unwrap_or_default(), function: AggregateFn::Sum, field });
        done = true;
    }
    done
}

/// A combo box choosing `value` among `options`; the value stays when it isn't one of them.
fn pick(ui: &mut Ui, id: &str, value: &mut String, options: &[String]) -> bool {
    let mut chosen = false;
    egui::ComboBox::from_id_salt(id.to_owned()).selected_text(value.clone()).show_ui(ui, |ui| {
        for o in options {
            chosen |= ui.selectable_value(value, o.clone(), o).clicked();
        }
    });
    chosen
}

/// Where the image editor leaves its request for a picture file, which the designer answers
/// with its file dialog (the panel has none).
fn picture_request_id() -> egui::Id {
    egui::Id::unique("reportcraft: choose a picture")
}

fn request_picture(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(picture_request_id(), true));
}

/// Whether the image editor asked for a picture file since the last call.
pub(crate) fn take_picture_request(ctx: &egui::Context) -> bool {
    ctx.data_mut(|d| d.remove_temp::<bool>(picture_request_id())).unwrap_or(false)
}

/// A colour kept as text (lines, boxes), edited with a colour button.
fn colour_text(ui: &mut Ui, text: &mut String) -> bool {
    let mut c = Color::parse(text).map_or([0, 0, 0], |c| [c.0, c.1, c.2]);
    let r = ui.color_edit_button_srgb(&mut c);
    *text = Color(c[0], c[1], c[2]).to_string();
    (r.changed() && !r.dragged()) || r.drag_stopped()
}

fn style(ui: &mut Ui, el: &mut Element) -> bool {
    let mut done = false;
    ui.horizontal(|ui| {
        ui.label(tl!("size"));
        done |= finished(&ui.add(egui::DragValue::new(&mut el.style.size_pt).speed(0.5).range(1.0..=400.0).suffix(" pt")));
        done |= ui.checkbox(&mut el.style.bold, tl!("bold")).changed();
        for (a, label) in [(Align::Left, "left"), (Align::Center, "centre"), (Align::Right, "right")] {
            done |= ui.radio_value(&mut el.style.align, a, tl!(label)).changed();
        }
    });
    ui.horizontal(|ui| {
        done |= optional_colour(ui, "colour", &mut el.style.color);
        done |= optional_colour(ui, "background", &mut el.style.background);
    });
    done
}

/// The format picker, after `label` (the element's format, a chart line's).
fn format(ui: &mut Ui, label: &str, f: &mut Option<Format>, locale: &str) -> bool {
    let mut done = false;
    let names = ["plain", "number", "currency", "percent", "date", "yes/no", "text"];
    let current = match f {
        None => "plain",
        Some(Format::Number { .. }) => "number",
        Some(Format::Currency { .. }) => "currency",
        Some(Format::Percent { .. }) => "percent",
        Some(Format::Date { .. }) => "date",
        Some(Format::Boolean { .. }) => "yes/no",
        Some(Format::Text { .. }) => "text",
    };
    ui.horizontal(|ui| {
        ui.label(tl!(label));
        egui::ComboBox::from_id_salt("format").selected_text(tl!(current)).show_ui(ui, |ui| {
            for n in names {
                if ui.selectable_label(n == current, tl!(n)).clicked() && n != current {
                    *f = match n {
                        "number" => Some(Format::Number { decimals: 2, grouping: true }),
                        "currency" => Some(Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true }),
                        "percent" => Some(Format::Percent { decimals: 1 }),
                        "date" => Some(Format::Date { pattern: None, from: None }),
                        "yes/no" => Some(Format::Boolean { true_text: None, false_text: None }),
                        "text" => Some(Format::Text { case: None, prefix: String::new(), suffix: String::new() }),
                        _ => None,
                    };
                    done = true;
                }
            }
        });
        let decimals = |ui: &mut Ui, d: &mut u8| finished(&ui.add(egui::DragValue::new(d).range(0..=10).prefix(format!("{} ", tl!("decimals")))));
        match f {
            Some(Format::Number { decimals: d, grouping }) => {
                done |= decimals(ui, d);
                done |= ui.checkbox(grouping, "thousands").changed();
            }
            Some(Format::Currency { symbol, decimals: d, symbol_after }) => {
                done |= finished(&ui.add(egui::TextEdit::singleline(symbol).desired_width(30.0)));
                done |= decimals(ui, d);
                done |= ui.checkbox(symbol_after, "symbol after").changed();
            }
            Some(Format::Percent { decimals: d }) => done |= decimals(ui, d),
            Some(Format::Date { pattern, from }) => {
                let mut p = pattern.clone().unwrap_or_default();
                done |= finished(&ui.add(egui::TextEdit::singleline(&mut p).hint_text(tl!("the locale's date, or %d/%m/%Y")).desired_width(140.0)));
                *pattern = (!p.trim().is_empty()).then_some(p);
                let kinds = [
                    (None, "stored as a date"),
                    (Some(DateNumber::Unix), "Unix seconds"),
                    (Some(DateNumber::UnixMs), "Unix milliseconds"),
                    (Some(DateNumber::Excel), "Excel serial"),
                ];
                let shown = kinds.iter().find(|(k, _)| k == from).map_or("stored as a date", |(_, n)| n);
                egui::ComboBox::from_id_salt("date from").selected_text(tl!(shown)).show_ui(ui, |ui| {
                    for (k, n) in kinds {
                        done |= ui.selectable_value(from, k, tl!(n)).changed();
                    }
                });
            }
            Some(Format::Boolean { true_text, false_text }) => {
                let style = reportcraft_model::locale_or_default(locale);
                done |= optional_text(ui, true_text, style.yes);
                done |= optional_text(ui, false_text, style.no);
            }
            Some(Format::Text { case, prefix, suffix }) => {
                done |= finished(&ui.add(egui::TextEdit::singleline(prefix).hint_text(tl!("before")).desired_width(50.0)));
                done |= finished(&ui.add(egui::TextEdit::singleline(suffix).hint_text(tl!("after")).desired_width(50.0)));
                let cases = [
                    (None, "as written"),
                    (Some(TextCase::Upper), "UPPER CASE"),
                    (Some(TextCase::Lower), "lower case"),
                    (Some(TextCase::Title), "Title Case"),
                ];
                let shown = cases.iter().find(|(c, _)| c == case).map_or("as written", |(_, n)| n);
                egui::ComboBox::from_id_salt("text case").selected_text(tl!(shown)).show_ui(ui, |ui| {
                    for (c, n) in cases {
                        if ui.selectable_label(c == *case, tl!(n)).clicked() && c != *case {
                            *case = c;
                            done = true;
                        }
                    }
                });
            }
            None => {}
        }
    });
    done
}

/// A text left blank for the default, shown as a hint: `true` when an edit is finished.
fn optional_text(ui: &mut Ui, text: &mut Option<String>, default: &str) -> bool {
    let mut t = text.clone().unwrap_or_default();
    let done = finished(&ui.add(egui::TextEdit::singleline(&mut t).hint_text(default).desired_width(50.0)));
    *text = (!t.is_empty()).then_some(t);
    done
}

/// The band editor (`name`: which band, as the detail band can limit its rows per page and page
/// headers and footers can skip the first page); `true` when an edit is finished.
pub(crate) fn band(ui: &mut Ui, b: &mut Band, name: &str) -> bool {
    let detail = name == "detail";
    let repeating = name == "page_header" || name == "page_footer";
    let mut done = false;
    ui.horizontal(|ui| {
        done |= length(ui, "height", &mut b.height_mm);
        done |= ui.checkbox(&mut b.keep_with_next, tl!("keep with next")).changed();
        done |= ui.checkbox(&mut b.can_shrink, tl!("can shrink")).on_hover_text(tl!("hidden or blank elements give their room back")).changed();
        done |= ui
            .checkbox(&mut b.hide_when_blank, tl!("hide when blank"))
            .on_hover_text(tl!("not printed when every field, formula or total in it is blank"))
            .changed();
    });
    done |= optional_formula(ui, "Show only if", &mut b.visible_if);
    done |= optional_formula(ui, "New page if", &mut b.page_break_before_if);
    if repeating {
        done |= ui.checkbox(&mut b.hide_on_first_page, tl!("not on the first page")).changed();
    } else {
        done |= optional_formula(ui, "New page after if", &mut b.page_break_after_if);
    }
    if detail {
        ui.horizontal(|ui| {
            let mut limited = b.rows_per_page.is_some();
            if ui.checkbox(&mut limited, tl!("rows per page")).changed() {
                b.rows_per_page = limited.then_some(b.rows_per_page.unwrap_or(20));
                done = true;
            }
            if let Some(n) = b.rows_per_page.as_mut() {
                done |= finished(&ui.add(egui::DragValue::new(n).range(1..=reportcraft_model::MAX_ROWS_PER_PAGE)));
                done |= ui
                    .checkbox(&mut b.fill_rows, tl!("fill with blank rows"))
                    .on_hover_text(tl!("after each outermost group, its lines and boxes fill the page up to that many rows"))
                    .changed();
            }
        });
    }
    done
}

/// What the report editor changes.
pub(crate) struct ReportDraft {
    pub title: String,
    pub locale: String,
    pub paper: String,
    pub landscape: bool,
    pub margin_mm: f64,
    /// One page fitted to its content (a dashboard).
    pub fit_to_content: bool,
}

/// The report editor; `true` when an edit is finished.
pub(crate) fn report(ui: &mut Ui, r: &mut ReportDraft) -> bool {
    let mut done = false;
    ui.horizontal(|ui| {
        ui.label(tl!("Title"));
        done |= finished(&ui.text_edit_singleline(&mut r.title));
        ui.label(tl!("Language"));
        egui::ComboBox::from_id_salt("locale").selected_text(r.locale.clone()).show_ui(ui, |ui| {
            for l in reportcraft_model::LOCALES {
                done |= ui.selectable_value(&mut r.locale, l.tag.to_owned(), l.tag).clicked();
            }
        });
    });
    ui.horizontal(|ui| {
        ui.label(tl!("Paper"));
        egui::ComboBox::from_id_salt("paper").selected_text(tl!(r.paper.as_str())).show_ui(ui, |ui| {
            for p in ["A4", "A3", "A5", "Letter", "Legal"] {
                done |= ui.selectable_value(&mut r.paper, p.to_owned(), p).clicked();
            }
        });
        done |= ui.checkbox(&mut r.landscape, tl!("landscape")).changed();
        done |= length(ui, "margins", &mut r.margin_mm);
    });
    done |= ui
        .checkbox(&mut r.fit_to_content, tl!("One page fitted to its content"))
        .on_hover_text(tl!("For a dashboard: no paper size and no page breaks; the page is as wide as its elements, and the page footer goes right below the last band."))
        .changed();
    done
}
