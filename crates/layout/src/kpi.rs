//! KPI tiles drawn as items: a light frame, the caption, the total in large type fitted to the
//! box, and, with a target, the share of it reached.

use reportcraft_core::{RowSet, Value};
use reportcraft_model::{AggregateFn, Align, Color, Content, Element, Format, LocaleStyle, Period, TextStyle};

use crate::{Item, Shape, aggregate, format, measure, row_of};

mod trend;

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
/// The smallest type a total keeps before the sparkline, then the change, give up their room.
const MIN_VALUE_PT: f64 = 10.0;
/// A sparkline's share of the tile's height, within bounds, and the room above and below it.
const SPARK_SHARE: f64 = 0.22;
const MIN_SPARK_MM: f64 = 4.0;
const MAX_SPARK_MM: f64 = 10.0;
const SPARK_GAP_MM: f64 = 0.8;
/// The arrow before a change: its share of the line's height, and the room after it.
const ARROW_SHARE: f64 = 0.5;
const ARROW_GAP_MM: f64 = 0.8;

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
    Item {
        x_mm: x,
        y_mm: y,
        width_mm: w.max(0.0),
        height_mm: h.max(0.0),
        style,
        text: t,
        shape: None,
        cell: None,
        pick: None,
        chart: None,
        angle: None,
    }
}

/// The tile of `el` over `summary`, its box's top-left corner at `(x, y)`, `width` wide; `target`
/// is its target worked out for the band (none when its formula gives no number). With a trend,
/// the tile shows the last period's total, that period's name beside the caption, the change
/// from the period before under the total and a sparkline of every period above the footer.
pub(crate) fn draw(
    el: &Element,
    (rows, summary): (&RowSet, &[usize]),
    target: Option<f64>,
    (x, y, width): (f64, f64, f64),
    locale: &LocaleStyle,
) -> Vec<Item> {
    let Content::Kpi { trend: trend_of, .. } = &el.content else { return Vec::new() };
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
        angle: None,
    }];
    let inner = (width - 2.0 * PAD_MM).max(0.0);
    if inner <= 0.0 || height <= 2.0 * PAD_MM {
        return items;
    }
    let periods = trend::totals(el, rows, summary);
    let period = trend_of.as_ref().map(|t| t.period).unwrap_or_default();
    let (total, title) = match periods.last() {
        Some((start, t)) => (t.map_or(Value::Null, Value::Number), format!("{} · {}", caption(el), trend::name(*start, period, locale))),
        None => (total(el, rows, summary), caption(el)),
    };
    let shown = written(&total, el, locale);
    let colour = match reached(el, target, &total) {
        Some(true) => Some(GOOD),
        Some(false) => Some(BAD),
        None => el.style.color,
    };
    let caption_pt = (el.style.size_pt * 0.9).clamp(6.0, 14.0);
    let caption_mm = measure::line_mm(caption_pt);
    let footer = target.map(|t| {
        let goal = written(&Value::Number(t), el, locale);
        match total.as_f64().filter(|_| t != 0.0) {
            Some(v) => format!("{} {goal} · {}{}%", locale.target, format::scale(v / t * 100.0, 0, None, locale), locale.unit_space),
            None => format!("{} {goal}", locale.target),
        }
    });
    let footer_mm = if footer.is_some() { caption_mm } else { 0.0 };
    let top = y + PAD_MM + caption_mm;
    let caption_style = TextStyle { size_pt: caption_pt, bold: false, align: el.style.align, color: Some(CAPTION_COLOR), background: None };
    items.push(text((x + PAD_MM, y + PAD_MM, inner, caption_mm), caption_style, title));
    // The change and the sparkline take their room first, given up (the sparkline first) where
    // the total would be left too small.
    let change = trend::change(&periods);
    let left = |change_mm: f64, spark_mm: f64| y + height - PAD_MM - footer_mm - spark_mm - change_mm - top;
    let mut change_mm = if change.is_some() { caption_mm } else { 0.0 };
    let mut spark_mm = if periods.len() > 1 { (height * SPARK_SHARE).clamp(MIN_SPARK_MM, MAX_SPARK_MM) } else { 0.0 };
    if left(change_mm, spark_mm) < measure::line_mm(MIN_VALUE_PT) {
        spark_mm = 0.0;
    }
    if left(change_mm, spark_mm) < measure::line_mm(MIN_VALUE_PT) {
        change_mm = 0.0;
    }
    // The total as large as the room left allows, never wider than the tile; right under the
    // caption, so the totals of tiles side by side share a line (as DOCX writes text: one
    // paragraph per line of items with the same top).
    let room = left(change_mm, spark_mm).max(0.0);
    let value_pt = value_size(&shown, room, inner);
    let value_mm = measure::line_mm(value_pt).min(room);
    let value_style = TextStyle { size_pt: value_pt, bold: true, align: el.style.align, color: colour, background: None };
    items.push(text((x + PAD_MM, top, inner, value_mm), value_style, shown));
    if let Some((percent, before)) = change.filter(|_| change_mm > 0.0) {
        let line = (x + PAD_MM, top + value_mm, inner, change_mm);
        items.extend(change_line(el, (percent, before, period), line, (caption_style, locale)));
    }
    if spark_mm > 0.0 {
        let last = colour.map_or_else(|| trend::SPARK.to_owned(), |c| format!("#{}", c.hex()));
        let area = (x + PAD_MM, y + height - PAD_MM - footer_mm - spark_mm + SPARK_GAP_MM, inner, spark_mm - 2.0 * SPARK_GAP_MM);
        items.extend(trend::sparkline(&periods, area, &last));
    }
    if let Some(f) = footer {
        let footer_style = TextStyle { color: colour.or(Some(CAPTION_COLOR)), ..caption_style };
        items.push(text((x + PAD_MM, y + height - PAD_MM - footer_mm, inner, footer_mm), footer_style, f));
    }
    items
}

/// The size of a total written `shown` in `room` mm of height and `inner` mm of width.
fn value_size(shown: &str, room: f64, inner: f64) -> f64 {
    let by_height = room / measure::line_mm(1.0);
    let by_width = match measure::width_mm(shown, 1.0, true) {
        // 90 % of the width: Word and browsers draw a slightly wider face than the metrics the
        // layout measures with, and a total that wraps there falls out of its tile.
        w if w > 0.0 => inner * WIDTH_SHARE / w,
        _ => MAX_VALUE_PT,
    };
    by_height.min(by_width).clamp(1.0, MAX_VALUE_PT)
}

/// The change from the period before in `(x, y, w, h)`: an arrow up or down, then its size and
/// the period it is compared with, placed as the tile aligns its texts; green when it goes the
/// good way (down, lower being better), red when not, grey when nothing changed.
fn change_line(
    el: &Element,
    (percent, before, period): (f64, chrono::NaiveDate, Period),
    (x, y, w, h): (f64, f64, f64, f64),
    (style, locale): (TextStyle, &LocaleStyle),
) -> Vec<Item> {
    let Content::Kpi { lower_is_better, .. } = &el.content else { return Vec::new() };
    let colour = if percent == 0.0 {
        CAPTION_COLOR
    } else if (percent > 0.0) != *lower_is_better {
        GOOD
    } else {
        BAD
    };
    let said = trend::change_text(percent, (before, period), locale);
    let size = h * ARROW_SHARE;
    let arrow = if percent == 0.0 { 0.0 } else { size + ARROW_GAP_MM };
    let tw = (measure::width_mm(&said, style.size_pt, false) + 0.5).min((w - arrow).max(0.0));
    let start = match style.align {
        Align::Center => x + (w - arrow - tw) / 2.0,
        Align::Right => x + w - arrow - tw,
        _ => x,
    }
    .max(x);
    let mut items = Vec::new();
    if percent != 0.0 {
        items.push(trend::arrow((start, y + (h - size) / 2.0), size, percent > 0.0, colour));
    }
    items.push(text((start + arrow, y, tw, h), TextStyle { color: Some(colour), align: Align::Left, ..style }, said));
    items
}
