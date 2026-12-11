//! Slicers drawn as items: a light frame, the caption, then one line per value of the field over
//! all the data, each with a box ticked when the viewer's filters keep it. Every line carries a
//! pick, so a click on it in the preview filters the report as a click on a chart's bar does.
//! Shown as a drop-down, a box with the values kept; as a range, the two bounds kept over a track
//! of the field's values: their whole frame picks with the choices the designer then offers.

use chrono::NaiveDate;
use reportcraft_core::{RowSet, Value};
use reportcraft_model::{Align, Content, Element, LocaleStyle, SlicerDisplay, TextStyle};

use crate::kpi::{CAPTION_COLOR, FRAME};
use crate::{Choice, Choices, Filter, Item, Pick, Shape, format, key, measure};

/// Room around the slicer's contents.
const PAD_MM: f64 = 2.0;
/// The tick box's side, as a share of a line's height.
const BOX_SHARE: f64 = 0.6;
/// A ticked box's fill.
const TICKED: &str = "#3a6ea5";
/// Most values a slicer lists, whatever its height.
const MAX_LINES: usize = 500;

/// The distinct values of `field` over `rows`, ascending, each with its key; a blank one last,
/// as `None` (a line named by the locale's word for it).
pub(crate) fn values(rows: &RowSet, field: &str) -> Vec<(String, Option<Value>)> {
    let Some(c) = rows.column_index(field) else { return Vec::new() };
    let mut v: Vec<&Value> = rows.rows.iter().map(|r| rows.value(r, c)).collect();
    v.sort_by(|a, b| a.sort_cmp(b));
    let mut seen = std::collections::HashSet::new();
    let mut lines: Vec<(String, Option<Value>)> = Vec::new();
    let mut blank = false;
    for value in v {
        let k = key(value);
        if k.is_empty() {
            blank = true;
        } else if seen.insert(k.clone()) {
            lines.push((k, Some(value.clone())));
        }
    }
    if blank {
        lines.push((String::new(), None));
    }
    lines
}

/// The caption a slicer shows: its label, else the field it lists.
fn caption(el: &Element) -> String {
    let Content::Slicer { field, label, .. } = &el.content else { return String::new() };
    label.as_ref().filter(|l| !l.trim().is_empty()).unwrap_or(field).clone()
}

fn item((x, y, w, h): (f64, f64, f64, f64), style: TextStyle, text: String, shape: Option<Shape>, pick: Option<Pick>) -> Item {
    Item { x_mm: x, y_mm: y, width_mm: w.max(0.0), height_mm: h.max(0.0), style, text, shape, cell: None, pick, chart: None, angle: None }
}

/// Where a slicer's values go: below its caption, `inner` wide and `room` high.
struct Area {
    x: f64,
    top: f64,
    inner: f64,
    room: f64,
}

/// The slicer of `el` over `all` (the rows before the filters), its box's top-left corner at
/// `(x, y)`, `width` wide.
pub(crate) fn draw(el: &Element, all: &RowSet, filters: &[Filter], (x, y, width): (f64, f64, f64), locale: &LocaleStyle) -> Vec<Item> {
    let Content::Slicer { field, display, .. } = &el.content else { return Vec::new() };
    let height = el.height_mm;
    let fill = el.style.background.map(|c| format!("#{}", c.hex()));
    let mut items = vec![item(
        (x, y, width, height),
        TextStyle::default(),
        String::new(),
        Some(Shape::Rect { border_mm: 0.3, border_color: FRAME.into(), fill }),
        None,
    )];
    let inner = (width - 2.0 * PAD_MM).max(0.0);
    if inner <= 0.0 || height <= 2.0 * PAD_MM {
        return items;
    }
    let caption_pt = (el.style.size_pt * 0.9).clamp(6.0, 14.0);
    let caption_mm = measure::line_mm(caption_pt);
    let caption_style = TextStyle { size_pt: caption_pt, bold: false, align: Align::Left, color: Some(CAPTION_COLOR), background: None };
    items.push(item((x + PAD_MM, y + PAD_MM, inner, caption_mm), caption_style, caption(el), None, None));
    let kept = filters.iter().find(|f| f.field.eq_ignore_ascii_case(field));
    let top = y + PAD_MM + caption_mm + 0.5;
    let area = Area { x: x + PAD_MM, top, inner, room: (y + height - PAD_MM - top).max(0.0) };
    let choices = match display {
        SlicerDisplay::List => {
            items.extend(list(el, field, all, kept, &area, locale));
            None
        }
        SlicerDisplay::Dropdown => {
            let values = values(all, field);
            items.extend(dropdown(el, &values, kept, &area, locale));
            let values = values.iter().map(|(k, v)| Choice { key: k.clone(), text: shown(el, v.as_ref(), locale) }).collect();
            Some(Choices { range: false, values })
        }
        SlicerDisplay::Range => {
            let points = points(all, field, el, locale);
            items.extend(range(el, &points, kept, &area, locale));
            (!points.is_empty()).then(|| Choices { range: true, values: points.into_iter().map(|(_, c)| c).collect() })
        }
    };
    // A drop-down or a range opens its choices from anywhere on it.
    if let (Some(choices), Some(frame)) = (choices, items.first_mut()) {
        frame.pick = Some(Pick { field: field.clone(), value: String::new(), choices: Some(choices) });
    }
    items
}

/// What a value shows: written in the slicer's format, or the locale's word for a blank.
fn shown(el: &Element, v: Option<&Value>, locale: &LocaleStyle) -> String {
    v.map_or_else(|| locale.blank.to_owned(), |v| format::write(v, el.format.as_ref(), locale))
}

/// One line per value, each with a tick box; a last line says how many don't fit.
fn list(el: &Element, field: &str, all: &RowSet, kept: Option<&Filter>, area: &Area, locale: &LocaleStyle) -> Vec<Item> {
    let mut items = Vec::new();
    let values = values(all, field);
    let line_mm = measure::line_mm(el.style.size_pt) + 0.8;
    let fits = ((area.room / line_mm).floor() as usize).min(MAX_LINES);
    // The last line says how many are left out when they don't all fit.
    let shown_lines = if values.len() > fits { fits.saturating_sub(1) } else { values.len() };
    let side = line_mm * BOX_SHARE;
    let text_style = TextStyle { align: Align::Left, background: None, ..el.style };
    for (k, (key, v)) in values.iter().take(shown_lines).enumerate() {
        let line_top = area.top + k as f64 * line_mm;
        let ticked = kept.is_some_and(|f| f.values.iter().any(|w| w == key || (key.is_empty() && w.trim().is_empty())));
        let pick = Some(Pick { field: field.to_owned(), value: key.clone(), choices: None });
        let tick = Shape::Rect { border_mm: 0.3, border_color: BOX_BORDER.into(), fill: ticked.then(|| TICKED.into()) };
        let box_top = line_top + (line_mm - side) / 2.0;
        items.push(item((area.x, box_top, side, side), TextStyle::default(), String::new(), Some(tick), pick.clone()));
        let text_x = area.x + side + 1.5;
        let style = TextStyle { bold: ticked || text_style.bold, ..text_style };
        items.push(item((text_x, line_top, area.x + area.inner - text_x, line_mm), style, shown(el, v.as_ref(), locale), None, pick));
    }
    if shown_lines < values.len() {
        let line_top = area.top + shown_lines as f64 * line_mm;
        let style = TextStyle { color: Some(CAPTION_COLOR), ..text_style };
        items.push(item((area.x, line_top, area.inner, line_mm), style, format!("… +{}", values.len() - shown_lines), None, None));
    }
    items
}

/// The border of a tick box and of a drop-down's or a range's boxes.
const BOX_BORDER: &str = "#7a808a";
/// The empty part of a range's track.
const TRACK: &str = "#d9d9d9";
/// Room inside a drop-down's or a range's box, around its text.
const BOX_PAD_MM: f64 = 1.0;

/// The height of a drop-down's or a range's box in `room`: a line with room around it, less when
/// the slicer is short; `None` when not even the line fits.
fn box_height(el: &Element, room: f64) -> Option<f64> {
    let line = measure::line_mm(el.style.size_pt);
    (room + 1e-9 >= line).then(|| (line + 2.0 * BOX_PAD_MM).min(room))
}

/// A box `(x, y, width, height)` with `text` in it, a line high in its middle; `right` keeps room
/// on its right.
fn text_box(el: &Element, (x, y, width, height): (f64, f64, f64, f64), (text, bold): (String, bool), right: f64) -> Vec<Item> {
    let line = measure::line_mm(el.style.size_pt);
    let frame = Shape::Rect { border_mm: 0.3, border_color: BOX_BORDER.into(), fill: None };
    let style = TextStyle { align: Align::Left, background: None, bold: bold || el.style.bold, ..el.style };
    vec![
        item((x, y, width, height), TextStyle::default(), String::new(), Some(frame), None),
        item((x + BOX_PAD_MM, y + ((height - line) / 2.0).max(0.0), width - 2.0 * BOX_PAD_MM - right, line), style, text, None, None),
    ]
}

/// One box with the values the filter keeps ("All" without one, "Lyon +2" when they don't fit)
/// and an arrow pointing down.
fn dropdown(el: &Element, values: &[(String, Option<Value>)], kept: Option<&Filter>, area: &Area, locale: &LocaleStyle) -> Vec<Item> {
    let Some(height) = box_height(el, area.room) else { return Vec::new() };
    let arrow = (measure::line_mm(el.style.size_pt) * 0.35).max(0.8);
    let room = area.inner - 2.0 * BOX_PAD_MM - 2.0 * arrow - 1.0;
    let (text, filtered) = selection(el, values, kept, room, locale);
    let mut items = text_box(el, (area.x, area.top, area.inner, height), (text, filtered), 2.0 * arrow + 1.0);
    let (cx, cy) = (area.x + area.inner - BOX_PAD_MM - arrow, area.top + height / 2.0);
    let points = vec![[cx - arrow, cy - arrow / 2.0], [cx + arrow, cy - arrow / 2.0], [cx, cy + arrow / 2.0]];
    items.push(item(
        (cx - arrow, cy - arrow / 2.0, 2.0 * arrow, arrow),
        TextStyle::default(),
        String::new(),
        Some(Shape::Polygon { points, fill: BOX_BORDER.into() }),
        None,
    ));
    items
}

/// What a drop-down shows, and whether a filter is set: the values kept, in the slicer's order,
/// or the first and how many more when they don't fit `room`; a range kept, as its bounds.
fn selection(el: &Element, values: &[(String, Option<Value>)], kept: Option<&Filter>, room: f64, locale: &LocaleStyle) -> (String, bool) {
    let Some(f) = kept else { return (locale.all.to_owned(), false) };
    let picked: Vec<String> = values
        .iter()
        .filter(|(k, _)| f.values.iter().any(|w| w == k || (k.is_empty() && w.trim().is_empty())))
        .map(|(_, v)| shown(el, v.as_ref(), locale))
        .collect();
    let text = match (picked.as_slice(), &f.range) {
        ([], Some(r)) => format!("{} – {}", r.from.as_deref().unwrap_or("…"), r.to.as_deref().unwrap_or("…")),
        ([], None) => return (locale.all.to_owned(), false),
        ([first, rest @ ..], _) => {
            let all = picked.join(", ");
            if rest.is_empty() || measure::width_mm(&all, el.style.size_pt, true) <= room { all } else { format!("{first} +{}", rest.len()) }
        }
    };
    (text, true)
}

/// A value of a range: a day, or a number.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
enum Point {
    Day(NaiveDate),
    Number(f64),
}

impl Point {
    /// Where it lies along the track's scale.
    fn at(self) -> f64 {
        match self {
            Point::Day(d) => f64::from(chrono::Datelike::num_days_from_ce(&d)),
            Point::Number(n) => n,
        }
    }

    /// The key a filter's bound reads it by.
    fn key(self) -> String {
        match self {
            Point::Day(d) => d.to_string(),
            Point::Number(n) => Value::Number(n).to_string(),
        }
    }
}

/// What a range slicer spans: the days of a field that holds dates, else its numbers, ascending
/// and once each, with their keys and texts. Values that read as neither are left out.
fn points(all: &RowSet, field: &str, el: &Element, locale: &LocaleStyle) -> Vec<(Point, Choice)> {
    let Some(c) = all.column_index(field) else { return Vec::new() };
    let read = |v: &Value| match v {
        Value::Int(_) | Value::Number(_) => v.as_f64().filter(|n| n.is_finite()).map(Point::Number),
        Value::Text(t) => crate::day(t).map(Point::Day).or_else(|| t.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(Point::Number)),
        Value::Null | Value::Bool(_) => None,
    };
    let mut points: Vec<Point> = all.rows.iter().filter_map(|r| read(all.value(r, c))).collect();
    // Dates when there are any: a field of dates with a stray number in it is still a date range.
    if points.iter().any(|p| matches!(p, Point::Day(_))) {
        points.retain(|p| matches!(p, Point::Day(_)));
    }
    points.sort_by(|a, b| a.at().total_cmp(&b.at()));
    points.dedup_by(|a, b| a.at() == b.at());
    points.into_iter().map(|p| (p, Choice { key: p.key(), text: point_text(el, p, locale) })).collect()
}

/// A point written for the reader: a day in the slicer's format, else the locale's dates; a
/// number in the slicer's format.
fn point_text(el: &Element, p: Point, locale: &LocaleStyle) -> String {
    match (p, el.format.as_ref()) {
        (Point::Day(d), None) => format::localized(d, locale.date_pattern, locale.names),
        (Point::Day(d), Some(f)) => format::write(&Value::Text(d.to_string()), Some(f), locale),
        (Point::Number(n), f) => format::write(&Value::Number(n), f, locale),
    }
}

/// A bound of the filter's range read as a point of the same kind as `like`.
fn bound(text: &str, like: Point) -> Option<Point> {
    match like {
        Point::Day(_) => crate::day(text).map(Point::Day),
        Point::Number(_) => text.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(Point::Number),
    }
}

/// A handle's radius on a range's track, and the track's thickness.
const HANDLE_MM: f64 = 1.2;
const TRACK_MM: f64 = 0.8;

/// The lowest and highest values kept, in two boxes side by side, over a track of every value
/// with the part kept in colour and a handle at each end.
fn range(el: &Element, points: &[(Point, Choice)], kept: Option<&Filter>, area: &Area, locale: &LocaleStyle) -> Vec<Item> {
    let Some(height) = box_height(el, area.room) else { return Vec::new() };
    let half = (area.inner - 2.0) / 2.0;
    let boxes = |(from, to): (String, String), bold: bool| {
        let mut items = text_box(el, (area.x, area.top, half, height), (from, bold), 0.0);
        items.extend(text_box(el, (area.x + half + 2.0, area.top, half, height), (to, bold), 0.0));
        items
    };
    let (Some((first, _)), Some((last, _))) = (points.first(), points.last()) else {
        return boxes(("–".into(), "–".into()), false);
    };
    let range = kept.and_then(|f| f.range.as_ref());
    let end = |b: Option<&String>, default: Point| b.and_then(|b| bound(b, default)).unwrap_or(default);
    let (from, to) = (end(range.and_then(|r| r.from.as_ref()), *first), end(range.and_then(|r| r.to.as_ref()), *last));
    let text = |p: Point| points.iter().find(|(q, _)| q.at() == p.at()).map_or_else(|| point_text(el, p, locale), |(_, c)| c.text.clone());
    let mut items = boxes((text(from), text(to)), range.is_some());
    let track_y = area.top + height + 1.0 + HANDLE_MM;
    if area.top + area.room + 1e-9 < track_y + HANDLE_MM {
        return items;
    }
    let (left, right) = (area.x + HANDLE_MM, area.x + area.inner - HANDLE_MM);
    let span = last.at() - first.at();
    let along = |p: Point, otherwise: f64| {
        if span > 0.0 { left + ((p.at() - first.at()) / span).clamp(0.0, 1.0) * (right - left) } else { otherwise }
    };
    let (a, b) = (along(from, left), along(to, right));
    let bar = |(x0, x1): (f64, f64), colour: &str| {
        let shape = Shape::Rect { border_mm: 0.0, border_color: colour.into(), fill: Some(colour.into()) };
        item((x0, track_y - TRACK_MM / 2.0, (x1 - x0).max(0.0), TRACK_MM), TextStyle::default(), String::new(), Some(shape), None)
    };
    items.push(bar((left, right), TRACK));
    items.push(bar((a.min(b), a.max(b)), TICKED));
    for at in [a, b] {
        let points: Vec<[f64; 2]> = (0..16)
            .map(|i| {
                let t = f64::from(i) * std::f64::consts::TAU / 16.0;
                [at + HANDLE_MM * t.cos(), track_y + HANDLE_MM * t.sin()]
            })
            .collect();
        let shape = Shape::Polygon { points, fill: TICKED.into() };
        items.push(item(
            (at - HANDLE_MM, track_y - HANDLE_MM, 2.0 * HANDLE_MM, 2.0 * HANDLE_MM),
            TextStyle::default(),
            String::new(),
            Some(shape),
            None,
        ));
    }
    items
}
