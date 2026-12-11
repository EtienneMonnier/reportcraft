//! Scatter charts: a point per category and series, at its total across and its total up, on
//! scales over the values' own ranges (zero is not added: a scatter shows how two values go
//! together, not how large they are).

use reportcraft_core::Value;
use reportcraft_model::{Align, Format, LocaleStyle};

use super::{
    AXIS, Area, GRID, Kept, LABEL_MM, MAX_STEPS, SCALE_PT, STEP_MM, colour_of, data_steps, decimals, overlaps, pick_from, shade, shape, text, ticks,
};
use crate::{Item, Pick, Shape, format, measure, named};

/// The least width of a step across: wider than up, as its values are written side by side.
const X_STEP_MM: f64 = 14.0;
/// A point's radius.
const DOT_MM: f64 = 1.0;

/// A scatter's point: its category, its series (their index), its totals across and up, each
/// as a number and as written.
pub(super) struct Dot<'a> {
    pub(super) category: &'a str,
    pub(super) series: usize,
    pub(super) x: (f64, String),
    pub(super) y: (f64, String),
}

/// A number and how it is written.
type Written<'a> = &'a dyn Fn(&Value) -> Option<(f64, String)>;

/// Totals as `table` has them: `[category][series]`.
type Totals = [Vec<Option<Value>>];

/// A scale's first and last value and step, and its values as written.
type Scale = ((f64, f64, f64), Vec<(f64, String)>);

/// The points of a chart's totals up (`ys`, `[category][series]`) and across (`xs`) where a
/// category and series has both as finite numbers, in the categories' order.
pub(super) fn dots<'a>(categories: &'a [String], (ys, xs): (&Totals, &Totals), (up, across): (Written<'_>, Written<'_>)) -> Vec<Dot<'a>> {
    let mut out = Vec::new();
    for (name, (yr, xr)) in categories.iter().zip(ys.iter().zip(xs)) {
        for (series, (y, x)) in yr.iter().zip(xr).enumerate() {
            let point = x.as_ref().and_then(across).zip(y.as_ref().and_then(up));
            if let Some((x, y)) = point.filter(|(x, y)| x.0.is_finite() && y.0.is_finite()) {
                out.push(Dot { category: name, series, x, y });
            }
        }
    }
    out
}

/// How a scatter is drawn.
pub(super) struct Style<'a> {
    /// The category field (what a click on a point filters on), the series' names, and what
    /// the viewer's filters keep (the rest faded).
    pub(super) field: &'a str,
    pub(super) series: &'a [String],
    pub(super) kept: Kept<'a>,
    /// Both scales with their gridlines, and the fields' names beside them.
    pub(super) scales: Option<Scales<'a>>,
    /// Each point's category written beside it, and what a blank one is called.
    pub(super) names: bool,
    pub(super) blank: &'a str,
}

/// A scatter's scales: the formats across and up, the report's locale, the fields across and up.
pub(super) struct Scales<'a> {
    pub(super) formats: (Option<&'a Format>, Option<&'a Format>),
    pub(super) locale: &'a LocaleStyle,
    pub(super) fields: (&'a str, &'a str),
}

/// The lowest and highest of `values`.
fn bounds(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)))
}

/// `lo..hi` with a twentieth of room either side (some room around a single value).
fn padded(lo: f64, hi: f64) -> (f64, f64) {
    let pad = if hi > lo { (hi - lo) / 20.0 } else { lo.abs().max(1.0) / 10.0 };
    (lo - pad, hi + pad)
}

/// A scale over `lo..hi` in at most `most` round steps, written in `format`.
fn scale(lo: f64, hi: f64, most: usize, format: Option<&Format>, locale: &LocaleStyle) -> Option<Scale> {
    let range = data_steps(lo, hi, most)?;
    let places = decimals(range.2);
    Some((range, ticks(range, |v| format::scale(v, places, format, locale))))
}

/// A round point at (`cx`, `cy`): a polygon of 16 sides.
fn dot((cx, cy): (f64, f64), colour: &str) -> Item {
    let points = (0..16)
        .map(|k| {
            let a = f64::from(k) * std::f64::consts::TAU / 16.0;
            [cx + DOT_MM * a.cos(), cy + DOT_MM * a.sin()]
        })
        .collect();
    shape(cx - DOT_MM, cy - DOT_MM, 2.0 * DOT_MM, 2.0 * DOT_MM, Shape::Polygon { points, fill: colour.to_owned() })
}

/// Where a scatter's plot goes in its area and how its values map onto it.
struct Plot {
    left: f64,
    width: f64,
    top: f64,
    bottom: f64,
    /// The values shown across and up.
    across: (f64, f64),
    up: (f64, f64),
}

impl Plot {
    fn x(&self, v: f64) -> f64 {
        let span = if self.across.1 > self.across.0 { self.across.1 - self.across.0 } else { 1.0 };
        self.left + (v - self.across.0) / span * self.width
    }

    fn y(&self, v: f64) -> f64 {
        let span = if self.up.1 > self.up.0 { self.up.1 - self.up.0 } else { 1.0 };
        self.bottom - (v - self.up.0) / span * (self.bottom - self.top)
    }
}

/// The points `dots` in `area`: with scales, a value scale up on the left and one across under
/// the plot, gridlines both ways and the fields' names (up above the plot, across under its
/// scale at its end); each point's name beside it when asked (left out where a text already
/// written is in the way). A click on a point or its name filters on its category.
pub(super) fn draw(items: &mut Vec<Item>, dots: &[Dot<'_>], style: &Style<'_>, (x0, top, w, h): Area) {
    let first = items.len();
    let line_h = measure::line_mm(SCALE_PT);
    let named_fields = style.scales.is_some();
    let plot_top = top + if named_fields { LABEL_MM } else { 0.0 } + DOT_MM;
    let plot_bottom = top + h - if named_fields { 2.0 * LABEL_MM } else { DOT_MM };
    if dots.is_empty() || plot_bottom - plot_top <= 2.0 || w <= 4.0 {
        return;
    }
    let (ylo, yhi) = bounds(dots.iter().map(|d| d.y.0));
    let (xlo, xhi) = bounds(dots.iter().map(|d| d.x.0));
    let most = |room: f64, step: f64| ((room / step).floor() as usize).clamp(1, MAX_STEPS);
    let up = style.scales.as_ref().and_then(|s| scale(ylo, yhi, most(plot_bottom - plot_top, STEP_MM), s.formats.1, s.locale));
    let widest = up.iter().flat_map(|(_, t)| t).map(|(_, l)| measure::width_mm(l, SCALE_PT, false)).fold(0.0, f64::max);
    let room = if up.is_some() { (widest + 1.5).min(w / 3.0) } else { DOT_MM };
    let across = style.scales.as_ref().and_then(|s| scale(xlo, xhi, most(w - room, X_STEP_MM), s.formats.0, s.locale));
    // The last value across is written centred on the plot's right edge.
    let last = across.as_ref().and_then(|(_, t)| t.last()).map_or(0.0, |(_, l)| measure::width_mm(l, SCALE_PT, false));
    let plot = Plot {
        left: x0 + room,
        width: (w - room - (last / 2.0).max(DOT_MM)).max(0.0),
        top: plot_top,
        bottom: plot_bottom,
        across: across.as_ref().map_or_else(|| padded(xlo, xhi), |(r, _)| (r.0, r.1)),
        up: up.as_ref().map_or_else(|| padded(ylo, yhi), |(r, _)| (r.0, r.1)),
    };
    let plot_h = plot.bottom - plot.top;
    for (v, label) in up.iter().flat_map(|(_, t)| t) {
        let y = plot.y(*v);
        items.push(text((x0, y - line_h / 2.0, room - 1.0, line_h), (SCALE_PT, Align::Right, false), label.clone()));
        if y < plot.bottom - 1e-6 {
            items.push(shape(plot.left, y, plot.width, 0.0, Shape::Line { thickness_mm: 0.1, color: GRID.into() }));
        }
    }
    for (v, label) in across.iter().flat_map(|(_, t)| t) {
        let x = plot.x(*v);
        let tw = measure::width_mm(label, SCALE_PT, false) + 0.5;
        items.push(text((x - tw / 2.0, plot.bottom + 0.5, tw, line_h), (SCALE_PT, Align::Center, false), label.clone()));
        if x > plot.left + 1e-6 {
            items.push(shape(x, plot.top, 0.0, plot_h, Shape::Line { thickness_mm: 0.1, color: GRID.into() }));
        }
    }
    items.push(shape(plot.left, plot.bottom, plot.width, 0.0, Shape::Line { thickness_mm: 0.2, color: AXIS.into() }));
    items.push(shape(plot.left, plot.top, 0.0, plot_h, Shape::Line { thickness_mm: 0.2, color: AXIS.into() }));
    if let Some(s) = &style.scales {
        items.push(text((x0, top, w, LABEL_MM - 0.5), (SCALE_PT, Align::Left, false), s.fields.1.to_owned()));
        let under = (plot.left, plot.bottom + LABEL_MM, plot.width, LABEL_MM - 0.5);
        items.push(text(under, (SCALE_PT, Align::Right, false), s.fields.0.to_owned()));
    }
    let at: Vec<(f64, f64)> = dots.iter().map(|d| (plot.x(d.x.0), plot.y(d.y.0))).collect();
    for (d, &point) in dots.iter().zip(&at) {
        let series = style.series.get(d.series).map_or("", String::as_str);
        let start = items.len();
        items.push(dot(point, &shade(colour_of(d.series), style.kept.keeps(d.category, series))));
        pick_from(items, start, style.field, d.category);
    }
    if style.names {
        // Names stay right of the value scale and inside the chart.
        names(items, (dots, &at), style, (first, (plot.left, top, x0 + w - plot.left, h)));
    }
}

/// Each point's category written beside it: right of it, else left of it, above or below it,
/// inside `bounds` and clear of every other point and of the texts written since `first`; left
/// out where no side is free. A click on a name filters on its category.
fn names(items: &mut Vec<Item>, (dots, at): (&[Dot<'_>], &[(f64, f64)]), style: &Style<'_>, (first, bounds): (usize, Area)) {
    let line_h = measure::line_mm(SCALE_PT);
    let (bx, by, bw, bh) = bounds;
    for (k, (d, &(px, py))) in dots.iter().zip(at).enumerate() {
        let shown = named(d.category, style.blank);
        let tw = measure::width_mm(shown, SCALE_PT, false) + 0.5;
        let (beside, gap) = (py - line_h / 2.0, DOT_MM + 0.8);
        let sides = [
            (px + gap, beside, Align::Left),
            (px - gap - tw, beside, Align::Right),
            (px - tw / 2.0, py - DOT_MM - 0.3 - line_h, Align::Center),
            (px - tw / 2.0, py + DOT_MM + 0.3, Align::Center),
        ];
        let free = |&&(left, top, _): &&(f64, f64, Align)| {
            let inside = left >= bx - 1e-6 && left + tw <= bx + bw + 1e-6 && top >= by - 1e-6 && top + line_h <= by + bh + 1e-6;
            let clear = at
                .iter()
                .enumerate()
                .all(|(j, &(cx, cy))| j == k || cx + DOT_MM <= left || left + tw <= cx - DOT_MM || cy + DOT_MM <= top || top + line_h <= cy - DOT_MM);
            inside && clear && !overlaps(items.get(first..).unwrap_or_default(), (left, top, tw, line_h), tw)
        };
        if let Some(&(left, top, align)) = sides.iter().find(free) {
            let mut name = text((left, top, tw, line_h), (SCALE_PT, align, false), shown.to_owned());
            name.pick = Some(Pick { field: style.field.to_owned(), value: d.category.to_owned(), choices: None });
            items.push(name);
        }
    }
}
