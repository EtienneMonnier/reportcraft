//! The choices of a slicer shown as a drop-down or a range, opened by a click on it in the
//! preview: its values to tick, or two sliders over them. Each change becomes `view.setFilter`.

use std::cmp::Ordering;

use egui::Ui;
use reportcraft_engine::ViewFilter;
use reportcraft_layout::{Choice, Choices};
use serde_json::{Value as Json, json};

/// An open slicer's choices.
pub(crate) struct Chooser {
    pub field: String,
    pub choices: Choices,
    /// Where it opens: where the click was.
    pub at: Option<egui::Pos2>,
    /// A range's sliders while one is dragged: the filter changes when it is let go.
    pub span: Option<(usize, usize)>,
}

/// The window of `chooser`; answers the `view.setFilter` parameters a change asks for, and
/// whether the window is still open.
pub(crate) fn window(ctx: &egui::Context, chooser: &mut Chooser, current: Option<&ViewFilter>) -> (Option<Json>, bool) {
    let mut open = true;
    let mut set = None;
    // One window for every slicer: its title is the field it filters.
    let mut window = egui::Window::new(chooser.field.as_str())
        .id(egui::Id::unique("reportcraft: slicer choices"))
        .collapsible(false)
        .resizable(false)
        .open(&mut open);
    if let Some(at) = chooser.at {
        window = window.default_pos(at);
    }
    window.show(ctx, |ui| {
        set = if chooser.choices.range { range(ui, chooser, current) } else { values(ui, &chooser.field, &chooser.choices.values, current) };
    });
    (set, open)
}

/// What a filter keeps, for the bar above the preview: its values, then its range ("… – 2026-06-30"
/// when it is open at the start).
pub(crate) fn filter_text(f: &ViewFilter) -> String {
    let range = f.range.as_ref().map(|r| format!("{} – {}", r.from.as_deref().unwrap_or("…"), r.to.as_deref().unwrap_or("…")));
    f.values.iter().cloned().chain(range).collect::<Vec<String>>().join(", ")
}

/// Whether `key` is among the values a filter keeps (a blank value as blank).
fn kept(values: &[String], key: &str) -> bool {
    values.iter().any(|v| v == key || (key.is_empty() && v.trim().is_empty()))
}

/// "All", then a tick box per value: ticking adds it to the values kept, unticking takes it out.
fn values(ui: &mut Ui, field: &str, choices: &[Choice], current: Option<&ViewFilter>) -> Option<Json> {
    let kept_values: Vec<String> = current.map(|f| f.values.clone()).unwrap_or_default();
    let mut set = None;
    let mut all = kept_values.is_empty();
    if ui.checkbox(&mut all, tl!("All")).changed() && all {
        set = Some(json!({"field": field}));
    }
    ui.separator();
    egui::ScrollArea::vertical().max_height(280.0).show(ui, |ui| {
        for c in choices {
            let mut on = kept(&kept_values, &c.key);
            if ui.checkbox(&mut on, &c.text).changed() {
                let values: Vec<&String> = if on {
                    kept_values.iter().chain(std::iter::once(&c.key)).collect()
                } else {
                    kept_values.iter().filter(|v| !(**v == c.key || (c.key.is_empty() && v.trim().is_empty()))).collect()
                };
                set = Some(json!({"field": field, "values": values}));
            }
        }
    });
    set
}

/// Keys in their order: numbers as numbers, anything else (ISO dates) as text.
fn order(a: &str, b: &str) -> Ordering {
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) => x.total_cmp(&y),
        _ => a.cmp(b),
    }
}

/// Where a filter's range falls among `choices`: the first value at or after its start, the last
/// at or before its end; the whole of them without a range.
pub(crate) fn span(choices: &[Choice], current: Option<&ViewFilter>) -> (usize, usize) {
    let last = choices.len().saturating_sub(1);
    let range = current.and_then(|f| f.range.as_ref());
    let from = range.and_then(|r| r.from.as_deref()).map_or(0, |b| choices.iter().position(|c| order(&c.key, b) != Ordering::Less).unwrap_or(last));
    let to = range.and_then(|r| r.to.as_deref()).map_or(last, |b| choices.iter().rposition(|c| order(&c.key, b) != Ordering::Greater).unwrap_or(0));
    (from, to)
}

/// The `view.setFilter` parameters for the values from `a` to `b`: no filter when they are all.
pub(crate) fn span_filter(field: &str, choices: &[Choice], (a, b): (usize, usize)) -> Json {
    let (a, b) = (a.min(b), a.max(b));
    match (choices.get(a), choices.get(b)) {
        (Some(from), Some(to)) if a > 0 || b + 1 < choices.len() => json!({"field": field, "from": from.key, "to": to.key}),
        _ => json!({"field": field}),
    }
}

/// Two sliders over the values, the first kept and the last; "Clear" keeps them all.
fn range(ui: &mut Ui, chooser: &mut Chooser, current: Option<&ViewFilter>) -> Option<Json> {
    let choices = &chooser.choices.values;
    let Some(last) = choices.len().checked_sub(1) else {
        ui.label("–");
        return None;
    };
    let (mut a, mut b) = chooser.span.unwrap_or_else(|| span(choices, current));
    let text = |i: usize| choices.get(i).map_or_else(String::new, |c| c.text.clone());
    let slider = |ui: &mut Ui, label: &str, i: &mut usize| {
        ui.horizontal(|ui| {
            ui.label(label);
            let r = ui.add(egui::Slider::new(i, 0..=last).show_value(false));
            ui.label(text(*i));
            r
        })
        .inner
    };
    let first = slider(ui, tl!("from"), &mut a);
    let second = slider(ui, tl!("to"), &mut b);
    let mut set = None;
    if first.changed() || second.changed() {
        chooser.span = Some((a, b));
    }
    let moving = first.dragged() || second.dragged();
    let let_go = first.drag_stopped() || second.drag_stopped();
    if let_go || ((first.changed() || second.changed()) && !moving) {
        set = Some(span_filter(&chooser.field, choices, (a, b)));
        chooser.span = None;
    }
    if ui.button(tl!("Clear")).clicked() {
        set = Some(json!({"field": chooser.field}));
        chooser.span = None;
    }
    set
}
