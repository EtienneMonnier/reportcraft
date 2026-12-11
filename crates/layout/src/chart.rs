//! Charts drawn as items: bars and markers as rectangles, lines as segments, pie wedges as
//! polygons, labels as text. Every writer that draws shapes and text draws a chart.

use reportcraft_core::{RowSet, Value};
use reportcraft_model::{Align, ChartKind, Content, Element, Format, LocaleStyle, MAX_CHART_CATEGORIES, TextStyle};

use crate::{Item, Pick, Shape, aggregate, format, measure, row_of};

/// The colours series and wedges take, in turn (chosen for contrast on white and with each other).
pub(crate) const PALETTE: &[&str] = &["#3b6ea8", "#e08a2e", "#4c9a5b", "#c44e52", "#8172b2", "#937860", "#d17fb5", "#7f7f7f"];

const LABEL_MM: f64 = 4.0;
const TITLE_MM: f64 = 6.0;
const AXIS: &str = "#666666";
const GRID: &str = "#d9d9d9";
/// Size of the scale's values, in points.
const SCALE_PT: f64 = 6.5;
/// Closest two steps of a value scale may be.
const STEP_MM: f64 = 6.0;
/// Most steps a value scale has.
const MAX_STEPS: usize = 10;

/// The categories in the order they first appear, each with its total.
pub(crate) fn series(el: &Element, rows: &RowSet, summary: &[usize]) -> Vec<(String, Value)> {
    let Content::Chart { category, value, function, .. } = &el.content else { return Vec::new() };
    let (Some(c), Some(v)) = (rows.column_index(category), rows.column_index(value)) else { return Vec::new() };
    let mut order: Vec<String> = Vec::new();
    let mut members: std::collections::HashMap<String, Vec<usize>> = std::collections::HashMap::new();
    for &r in summary {
        let key = rows.value(row_of(rows, r), c).to_string();
        let entry = members.entry(key.clone()).or_default();
        if entry.is_empty() {
            if order.len() >= MAX_CHART_CATEGORIES {
                continue;
            }
            order.push(key);
        }
        entry.push(r);
    }
    order
        .into_iter()
        .map(|k| {
            let rs = members.get(&k).map_or(&[][..], Vec::as_slice);
            let total = aggregate(*function, rs.iter().map(|&r| rows.value(row_of(rows, r), v)));
            (k, total)
        })
        .collect()
}

/// A text item in the box `(x, y, w, h)`, styled `(size, alignment, bold)`.
fn text((x, y, w, h): (f64, f64, f64, f64), (size_pt, align, bold): (f64, Align, bool), t: String) -> Item {
    Item {
        x_mm: x,
        y_mm: y,
        width_mm: w.max(0.0),
        height_mm: h,
        style: TextStyle { size_pt, bold, align, ..TextStyle::default() },
        text: t,
        shape: None,
        cell: None,
        pick: None,
    }
}

fn shape(x: f64, y: f64, w: f64, h: f64, shape: Shape) -> Item {
    Item { x_mm: x, y_mm: y, width_mm: w, height_mm: h, style: TextStyle::default(), text: String::new(), shape: Some(shape), cell: None, pick: None }
}

fn filled(x: f64, y: f64, w: f64, h: f64, colour: &str) -> Item {
    shape(x, y, w, h, Shape::Rect { border_mm: 0.0, border_color: colour.into(), fill: Some(colour.into()) })
}

/// `colour` (`#rrggbb`) washed towards white: a category the viewer's filter leaves out, still
/// shown in the chart it was picked from.
fn faded(colour: &str) -> String {
    let channel = |i: usize| colour.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()).unwrap_or(0);
    let wash = |c: u8| (f64::from(c) + (255.0 - f64::from(c)) * FADE).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", wash(channel(1)), wash(channel(3)), wash(channel(5)))
}

/// How far a left-out category's colour goes towards white.
const FADE: f64 = 0.7;

/// The colour of category `label`: `colour`, faded when `kept` (the values a filter on the
/// category keeps) leaves it out.
fn tint(colour: &str, label: &str, kept: Option<&[String]>) -> String {
    match kept {
        Some(values) if !values.iter().any(|v| v == label) => faded(colour),
        _ => colour.to_owned(),
    }
}

/// The chart of `el` in `area` (its box's top-left corner on the page, and its width). With
/// `kept`, the chart shows every category and fades those the viewer's filter leaves out (the
/// chart the filter was picked from, as dashboards highlight it).
pub(crate) fn draw(
    el: &Element,
    rows: &RowSet,
    summary: &[usize],
    area: (f64, f64, f64),
    locale: &LocaleStyle,
    kept: Option<&[String]>,
) -> Vec<Item> {
    let Content::Chart { chart: kind, title, category, axis, hide_values, .. } = &el.content else { return Vec::new() };
    let (x0, mut top, w) = area;
    let bottom = area.1 + el.height_mm;
    let mut items = Vec::new();
    if let Some(t) = title.as_ref().filter(|t| !t.is_empty()) {
        items.push(text((x0, top, w, TITLE_MM - 1.0), (9.0, Align::Center, true), t.clone()));
        top += TITLE_MM;
    }
    let data = series(el, rows, summary);
    let values: Vec<(String, f64, String)> =
        data.iter().filter_map(|(k, v)| v.as_f64().map(|n| (k.clone(), n, format::write(v, el.format.as_ref(), locale)))).collect();
    match kind {
        ChartKind::Pie => pie(&mut items, &values, (category, kept), (x0, top, w, bottom - top)),
        ChartKind::Bar | ChartKind::Line => {
            let style = Axes { kind: *kind, field: category, kept, scale: axis.then_some((el.format.as_ref(), locale)), values: !hide_values };
            axes(&mut items, &values, &style, (x0, top, w, bottom - top));
        }
    }
    items
}

/// Marks the items from `first` on as picking `field` = `value` (a click filters on that category).
fn pick_from(items: &mut [Item], first: usize, field: &str, value: &str) {
    for it in items.iter_mut().skip(first) {
        it.pick = Some(Pick { field: field.to_owned(), value: value.to_owned() });
    }
}

/// How bars or a line are drawn.
struct Axes<'a> {
    kind: ChartKind,
    /// The category field (what a click on a bar or point filters on).
    field: &'a str,
    /// The categories the viewer's filter keeps, when the chart is highlighted.
    kept: Option<&'a [String]>,
    /// A value scale on the left, written in the values' format and the report's locale.
    scale: Option<(Option<&'a Format>, &'a LocaleStyle)>,
    /// Each total written over its bar or point.
    values: bool,
}

/// A value scale over `lo..hi` (zero included): its first and last value and the step between,
/// each a whole number of steps of 1, 2, 2.5 or 5 times a power of ten, at most `most` steps
/// (one more when the ends fall between steps). `None` when the values aren't finite.
pub(crate) fn steps(lo: f64, hi: f64, most: usize) -> Option<(f64, f64, f64)> {
    let (lo, hi) = (lo.min(0.0), hi.max(0.0));
    let span = if hi > lo { hi - lo } else { 1.0 };
    let raw = span / most.max(1) as f64;
    if !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let power = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().map(|m| m * power).find(|s| *s >= raw * (1.0 - 1e-9)).unwrap_or(10.0 * power);
    // A little slack, so that 3.0000000001 steps is 3, not 4.
    let start = (lo / step + 1e-9).floor() * step;
    let end = (hi / step - 1e-9).ceil() * step;
    let end = if end > start { end } else { start + step };
    (step.is_finite() && step > 0.0 && end.is_finite() && start.is_finite()).then_some((start, end, step))
}

/// The decimals a scale needs to write its step (0 for 500, 1 for 2.5, 2 for 0.25).
fn decimals(step: f64) -> u8 {
    (0..6u8)
        .find(|&d| {
            let scaled = step * 10f64.powi(i32::from(d));
            (scaled - scaled.round()).abs() < 1e-6 * scaled.abs()
        })
        .unwrap_or(6)
}

/// The values of a scale `(start, end, step)` from the bottom up, each written as `write` says.
fn ticks((start, end, step): (f64, f64, f64), write: impl Fn(f64) -> String) -> Vec<(f64, String)> {
    let n = ((end - start) / step).round().clamp(0.0, (MAX_STEPS * 2) as f64) as usize;
    (0..=n)
        .map(|i| {
            // Rounded to the step, so that 0.1 + 0.2 is written 0.3 and zero has no sign.
            let v = ((start + step * i as f64) / step).round() * step + 0.0;
            (v, write(v))
        })
        .collect()
}

/// Bars or a line over a zero baseline, with a category below each and its total above, and a
/// value scale on the left when asked.
fn axes(items: &mut Vec<Item>, values: &[(String, f64, String)], style: &Axes<'_>, (x0, top, w, h): (f64, f64, f64, f64)) {
    let mut lo = values.iter().map(|v| v.1).fold(0.0, f64::min);
    let mut hi = values.iter().map(|v| v.1).fold(0.0, f64::max);
    // The categories' names along the bottom, and above them room for the totals written under
    // the bars that go below zero.
    let names_y = top + h - LABEL_MM;
    let plot_top = top + LABEL_MM;
    let plot_bottom = if style.values && lo < 0.0 { names_y - LABEL_MM } else { names_y };
    let plot_h = plot_bottom - plot_top;
    if plot_h <= 1.0 || w <= 2.0 {
        return;
    }
    let mut scale = Vec::new();
    if let Some((format, locale)) = style.scale {
        let most = ((plot_h / STEP_MM).floor() as usize).clamp(1, MAX_STEPS);
        if let Some(range) = steps(lo, hi, most) {
            let places = decimals(range.2);
            scale = ticks(range, |v| format::scale(v, places, format, locale));
            (lo, hi) = (range.0, range.1);
        }
    }
    let span = if hi > lo { hi - lo } else { 1.0 };
    let ypos = |v: f64| plot_bottom - (v - lo) / span * plot_h;
    // The scale's values take the room their longest one needs, at most a third of the chart.
    let widest = scale.iter().map(|(_, t)| measure::width_mm(t, SCALE_PT, false)).fold(0.0, f64::max);
    let room = if scale.is_empty() { 0.0 } else { (widest + 1.5).min(w / 3.0) };
    let (x0, w) = (x0 + room, w - room);
    let line_h = measure::line_mm(SCALE_PT);
    for (v, label) in &scale {
        let y = ypos(*v);
        items.push(text((x0 - room, y - line_h / 2.0, room - 1.0, line_h), (SCALE_PT, Align::Right, false), label.clone()));
        if v.abs() > span * 1e-9 {
            items.push(shape(x0, y, w, 0.0, Shape::Line { thickness_mm: 0.1, color: GRID.into() }));
        }
    }
    let base = ypos(0.0);
    items.push(shape(x0, base, w, 0.0, Shape::Line { thickness_mm: 0.2, color: AXIS.into() }));
    let n = values.len().max(1) as f64;
    let slot = w / n;
    let mut previous: Option<(f64, f64)> = None;
    for (i, (label, v, shown)) in values.iter().enumerate() {
        let first = items.len();
        let cx = x0 + slot * (i as f64 + 0.5);
        let y = ypos(*v);
        let colour = tint(PALETTE[0], label, style.kept);
        match style.kind {
            ChartKind::Bar => {
                let bw = slot * 0.7;
                items.push(filled(cx - bw / 2.0, y.min(base), bw, (y - base).abs(), &colour));
            }
            _ => {
                if let Some((px, py)) = previous {
                    items.push(shape(px, py, cx - px, y - py, Shape::Line { thickness_mm: 0.5, color: colour.clone() }));
                }
                items.push(filled(cx - 0.6, y - 0.6, 1.2, 1.2, &colour));
                previous = Some((cx, y));
            }
        }
        if style.values {
            let value_y = if *v >= 0.0 { y - LABEL_MM + 0.5 } else { y + 0.5 };
            items.push(text((x0 + slot * i as f64, value_y, slot, LABEL_MM - 0.5), (6.5, Align::Center, false), shown.clone()));
        }
        items.push(text((x0 + slot * i as f64, names_y + 0.5, slot, LABEL_MM - 0.5), (7.0, Align::Center, false), label.clone()));
        // Not the segment from the previous point: it belongs to two categories.
        let segment = usize::from(style.kind == ChartKind::Line && i > 0);
        pick_from(items, first + segment, style.field, label);
    }
}

/// Wedges from the top, clockwise, and a legend with each category's share.
fn pie(items: &mut Vec<Item>, values: &[(String, f64, String)], (field, kept): (&str, Option<&[String]>), (x0, top, w, h): (f64, f64, f64, f64)) {
    let positive: Vec<&(String, f64, String)> = values.iter().filter(|v| v.1 > 0.0).collect();
    let total: f64 = positive.iter().map(|v| v.1).sum();
    let r = (h.min(w * 0.55) / 2.0 - 0.5).max(0.0);
    if total <= 0.0 || r <= 0.5 {
        return;
    }
    let (cx, cy) = (x0 + r + 0.5, top + h / 2.0);
    let mut angle = -std::f64::consts::FRAC_PI_2;
    let legend_x = cx + r + 4.0;
    for (i, (label, v, _)) in positive.iter().enumerate() {
        let first = items.len();
        let colour = tint(PALETTE[i % PALETTE.len()], label, kept);
        let sweep = v / total * std::f64::consts::TAU;
        // The arc in steps of at most 5 degrees.
        let steps = ((sweep.to_degrees() / 5.0).ceil() as usize).max(1);
        let mut points = vec![[cx, cy]];
        for s in 0..=steps {
            let a = angle + sweep * s as f64 / steps as f64;
            points.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
        angle += sweep;
        items.push(shape(cx - r, cy - r, 2.0 * r, 2.0 * r, Shape::Polygon { points, fill: colour.clone() }));
        let row_y = top + i as f64 * 4.5;
        if row_y + 4.0 <= top + h {
            items.push(filled(legend_x, row_y + 0.8, 2.6, 2.6, &colour));
            let share = format!("{label}  {:.1} %", v / total * 100.0);
            items.push(text((legend_x + 3.6, row_y, (x0 + w - legend_x - 3.6).max(0.0), 4.0), (7.0, Align::Left, false), share));
        }
        pick_from(items, first, field, label);
    }
}

#[cfg(test)]
mod tests {
    use super::{decimals, steps, ticks};

    #[test]
    fn scales_take_round_steps_that_cover_the_values_and_zero() {
        // 1,578 in at most 5 steps: steps of 500 up to 2,000.
        assert_eq!(steps(0.0, 1578.0, 5), Some((0.0, 2000.0, 500.0)));
        // Negative totals: the scale goes below zero by whole steps.
        assert_eq!(steps(-30.0, 120.0, 5), Some((-50.0, 150.0, 50.0)));
        // All above zero: the scale still starts at zero (bars stand on it).
        assert_eq!(steps(40.0, 90.0, 4), Some((0.0, 100.0, 25.0)));
        // A value on a step ends the scale there, not one step further.
        assert_eq!(steps(0.0, 300.0, 3), Some((0.0, 300.0, 100.0)));
        // Small values and nothing at all.
        assert_eq!(steps(0.0, 0.18, 4), Some((0.0, 0.2, 0.05)));
        assert_eq!(steps(0.0, 0.0, 5), Some((0.0, 0.2, 0.2)));
        assert_eq!(steps(f64::NEG_INFINITY, 3.0, 5), None);
        assert_eq!(steps(0.0, f64::NAN, 5).map(|s| s.2.is_finite()), Some(true), "NaN is ignored by min and max");
    }

    #[test]
    fn steps_are_written_with_the_decimals_they_need() {
        assert_eq!([500.0, 2.5, 0.25, 0.05, 0.2, 1e-9].map(decimals), [0, 1, 2, 2, 1, 6]);
        let written: Vec<(f64, String)> = ticks((0.0, 0.3, 0.1), |v| format!("{v:.1}"));
        assert_eq!(written.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(), ["0.0", "0.1", "0.2", "0.3"]);
        let negative = ticks((-50.0, 0.0, 50.0), |v| v.to_string());
        assert_eq!(negative.iter().map(|t| t.1.as_str()).collect::<Vec<_>>(), ["-50", "0"], "zero has no sign");
    }
}
