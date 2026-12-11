//! KPI tiles drawn as items: a light frame, the caption, the total in large type fitted to the
//! box, and, with a target, the share of it reached.

use reportcraft_core::{RowSet, Value};
use reportcraft_model::{AggregateFn, Color, Content, Element, Format, LocaleStyle, TextStyle};

use crate::{Item, Shape, aggregate, format, measure, row_of};

pub(crate) const FRAME: &str = "#d0d4da";
pub(crate) const CAPTION_COLOR: Color = Color(0x55, 0x5b, 0x66);
/// Reached (or, lower being better, not exceeded) and missed.
pub(crate) const GOOD: Color = Color(0x2e, 0x7d, 0x32);
pub(crate) const BAD: Color = Color(0xc6, 0x28, 0x28);
/// Room around the tile's contents.
const PAD_MM: f64 = 2.0;
/// The share of the tile's inner width the total may take.
const WIDTH_SHARE: f64 = 0.9;
/// The largest type the total takes, however large the tile.
const MAX_VALUE_PT: f64 = 60.0;

/// The tile's total over `summary` (Null when the field isn't in the data).
pub(crate) fn total(el: &Element, rows: &RowSet, summary: &[usize]) -> Value {
    let Content::Kpi { value, function, .. } = &el.content else { return Value::Null };
    let Some(c) = rows.column_index(value) else { return Value::Null };
    match aggregate(*function, summary.iter().map(|&r| rows.value(row_of(rows, r), c))) {
        // A count of nothing is 0, as a sum of nothing shows nothing.
        Value::Null if *function == AggregateFn::Count => Value::Int(0),
        v => v,
    }
}

/// A number as the tile writes it: with the element's format, else grouped, with two decimals
/// unless it is whole (a tile is read at a glance: `1,234,568`, not `1234567.8`).
fn written(value: &Value, el: &Element, locale: &LocaleStyle) -> String {
    let fallback;
    let format = match (&el.format, value.as_f64()) {
        (Some(f), _) => Some(f),
        (None, Some(n)) => {
            fallback = Format::Number { decimals: if n.fract() == 0.0 { 0 } else { 2 }, grouping: true };
            Some(&fallback)
        }
        (None, None) => None,
    };
    format::write(value, format, locale)
}

/// The caption a tile shows: its label, else the field it totals (the designer writes a label
/// in the user's language when it inserts a tile).
pub(crate) fn caption(el: &Element) -> String {
    let Content::Kpi { value, label, .. } = &el.content else { return String::new() };
    label.as_ref().filter(|l| !l.trim().is_empty()).unwrap_or(value).clone()
}

/// Whether the total meets the target: `None` without a target or a number to compare.
pub(crate) fn reached(el: &Element, target: Option<f64>, total: &Value) -> Option<bool> {
    let Content::Kpi { lower_is_better, .. } = &el.content else { return None };
    let (v, target) = (total.as_f64()?, target?);
    Some(if *lower_is_better { v <= target } else { v >= target })
}

fn text((x, y, w, h): (f64, f64, f64, f64), style: TextStyle, t: String) -> Item {
    Item { x_mm: x, y_mm: y, width_mm: w.max(0.0), height_mm: h.max(0.0), style, text: t, shape: None, cell: None, pick: None, chart: None }
}

/// The tile of `el` over `summary`, its box's top-left corner at `(x, y)`, `width` wide; `target`
/// is its target worked out for the band (none when its formula gives no number).
pub(crate) fn draw(
    el: &Element,
    (rows, summary): (&RowSet, &[usize]),
    target: Option<f64>,
    (x, y, width): (f64, f64, f64),
    locale: &LocaleStyle,
) -> Vec<Item> {
    if !matches!(el.content, Content::Kpi { .. }) {
        return Vec::new();
    }
    let height = el.height_mm;
    let mut items = vec![Item {
        x_mm: x,
        y_mm: y,
        width_mm: width,
        height_mm: height,
        style: TextStyle::default(),
        text: String::new(),
        shape: Some(Shape::Rect { border_mm: 0.3, border_color: FRAME.into(), fill: el.style.background.map(|c| format!("#{}", c.hex())) }),
        cell: None,
        pick: None,
        chart: None,
    }];
    let inner = (width - 2.0 * PAD_MM).max(0.0);
    if inner <= 0.0 || height <= 2.0 * PAD_MM {
        return items;
    }
    let total = total(el, rows, summary);
    let shown = written(&total, el, locale);
    let reached = reached(el, target, &total);
    let colour = match reached {
        Some(true) => Some(GOOD),
        Some(false) => Some(BAD),
        None => el.style.color,
    };
    let caption_pt = (el.style.size_pt * 0.9).clamp(6.0, 14.0);
    let caption_mm = measure::line_mm(caption_pt);
    let footer = target.map(|t| {
        let goal = written(&Value::Number(t), el, locale);
        match total.as_f64().filter(|_| t != 0.0) {
            Some(v) => format!("{} {goal} · {:.0}{}%", locale.target, v / t * 100.0, locale.unit_space),
            None => format!("{} {goal}", locale.target),
        }
    });
    let footer_mm = if footer.is_some() { caption_mm } else { 0.0 };
    let mut top = y + PAD_MM;
    let caption_style = TextStyle { size_pt: caption_pt, bold: false, align: el.style.align, color: Some(CAPTION_COLOR), background: None };
    items.push(text((x + PAD_MM, top, inner, caption_mm), caption_style, caption(el)));
    top += caption_mm;
    // The total as large as the room left allows, never wider than the tile.
    let room = (y + height - PAD_MM - footer_mm - top).max(0.0);
    let by_height = room / measure::line_mm(1.0);
    let by_width = match measure::width_mm(&shown, 1.0, true) {
        // 90 % of the width: Word and browsers draw a slightly wider face than the metrics the
        // layout measures with, and a total that wraps there falls out of its tile.
        w if w > 0.0 => inner * WIDTH_SHARE / w,
        _ => MAX_VALUE_PT,
    };
    let value_pt = by_height.min(by_width).clamp(1.0, MAX_VALUE_PT);
    let value_mm = measure::line_mm(value_pt).min(room);
    // Right under the caption, so the totals of tiles side by side share a line (as DOCX writes
    // text: one paragraph per line of items with the same top).
    let value_top = top;
    let value_style = TextStyle { size_pt: value_pt, bold: true, align: el.style.align, color: colour, background: None };
    items.push(text((x + PAD_MM, value_top, inner, value_mm), value_style, shown));
    if let Some(f) = footer {
        let footer_style = TextStyle { color: colour.or(Some(CAPTION_COLOR)), ..caption_style };
        items.push(text((x + PAD_MM, y + height - PAD_MM - footer_mm, inner, footer_mm), footer_style, f));
    }
    items
}
