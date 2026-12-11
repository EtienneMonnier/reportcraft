//! Slicers drawn as items: a light frame, the caption, then one line per value of the field over
//! all the data, each with a box ticked when the viewer's filters keep it. Every line carries a
//! pick, so a click on it in the preview filters the report as a click on a chart's bar does.

use reportcraft_core::{RowSet, Value};
use reportcraft_model::{Align, Content, Element, LocaleStyle, TextStyle};

use crate::kpi::{CAPTION_COLOR, FRAME};
use crate::{Filter, Item, Pick, Shape, format, key, measure};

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
    let Content::Slicer { field, label } = &el.content else { return String::new() };
    label.as_ref().filter(|l| !l.trim().is_empty()).unwrap_or(field).clone()
}

fn item((x, y, w, h): (f64, f64, f64, f64), style: TextStyle, text: String, shape: Option<Shape>, pick: Option<Pick>) -> Item {
    Item { x_mm: x, y_mm: y, width_mm: w.max(0.0), height_mm: h.max(0.0), style, text, shape, cell: None, pick, chart: None }
}

/// The slicer of `el` over `all` (the rows before the filters), its box's top-left corner at
/// `(x, y)`, `width` wide.
pub(crate) fn draw(el: &Element, all: &RowSet, filters: &[Filter], (x, y, width): (f64, f64, f64), locale: &LocaleStyle) -> Vec<Item> {
    let Content::Slicer { field, .. } = &el.content else { return Vec::new() };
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
    let kept: Option<&Vec<String>> = filters.iter().find(|f| f.field.eq_ignore_ascii_case(field)).map(|f| &f.values);
    let values = values(all, field);
    let line_mm = measure::line_mm(el.style.size_pt) + 0.8;
    let top = y + PAD_MM + caption_mm + 0.5;
    let room = (y + height - PAD_MM - top).max(0.0);
    let fits = ((room / line_mm).floor() as usize).min(MAX_LINES);
    // The last line says how many are left out when they don't all fit.
    let shown = if values.len() > fits { fits.saturating_sub(1) } else { values.len() };
    let side = line_mm * BOX_SHARE;
    let text_style = TextStyle { align: Align::Left, background: None, ..el.style };
    for (k, (key, v)) in values.iter().take(shown).enumerate() {
        let line_top = top + k as f64 * line_mm;
        let ticked = kept.is_some_and(|vals| vals.iter().any(|f| f == key || (key.is_empty() && f.trim().is_empty())));
        let pick = Some(Pick { field: field.clone(), value: key.clone() });
        let tick = Shape::Rect { border_mm: 0.3, border_color: "#7a808a".into(), fill: ticked.then(|| TICKED.into()) };
        let box_top = line_top + (line_mm - side) / 2.0;
        items.push(item((x + PAD_MM, box_top, side, side), TextStyle::default(), String::new(), Some(tick), pick.clone()));
        let text_x = x + PAD_MM + side + 1.5;
        let style = TextStyle { bold: ticked || text_style.bold, ..text_style };
        let shown = v.as_ref().map_or_else(|| locale.blank.to_owned(), |v| format::write(v, el.format.as_ref(), locale));
        items.push(item((text_x, line_top, x + width - PAD_MM - text_x, line_mm), style, shown, None, pick));
    }
    if shown < values.len() {
        let line_top = top + shown as f64 * line_mm;
        let style = TextStyle { color: Some(CAPTION_COLOR), ..text_style };
        items.push(item((x + PAD_MM, line_top, inner, line_mm), style, format!("… +{}", values.len() - shown), None, None));
    }
    items
}
