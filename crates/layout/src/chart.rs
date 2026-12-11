//! Charts drawn as items: bars and markers as rectangles, lines as segments, pie wedges as
//! polygons, labels as text. Every writer that draws shapes and text draws a chart.

use std::collections::HashMap;

use reportcraft_core::{RowSet, Value};
use reportcraft_model::{
    AggregateFn, Align, ChartKind, Color, Content, Element, Format, LegendPosition, LocaleStyle, MAX_CHART_CATEGORIES, MAX_CHART_SERIES, TextStyle,
};

use crate::{ChartData, ChartPart, Item, LineData, Pick, ScatterX, Shape, aggregate, format, key, measure, named, row_of};

mod scatter;

/// The colours series and wedges take, in turn (chosen for contrast on white and with each other).
pub(crate) const PALETTE: &[&str] = &["#3b6ea8", "#e08a2e", "#4c9a5b", "#c44e52", "#8172b2", "#937860", "#d17fb5", "#7f7f7f"];

const LABEL_MM: f64 = 4.0;
/// Size of the categories' names, in points.
const NAME_PT: f64 = 7.0;
/// How far names are tilted when they don't fit level, in degrees counter-clockwise: they read
/// upwards to their category, as spreadsheets tilt crowded names.
const TILT_DEG: f64 = 45.0;
/// The most of a chart's height tilted names take: longer names are shortened.
const TILT_SHARE: f64 = 0.4;
/// What a tilted name's box has beyond its text.
const TILT_PAD_MM: f64 = 0.2;
/// Slots this wide keep names on two lines, a word too long shortened; in narrower ones, names
/// that don't fit whole on two lines are tilted.
const TWO_LINES_MM: f64 = 10.0;
/// The most a chart's plot moves right to make room for its first tilted name, as a share of its
/// width.
const TILT_INDENT_SHARE: f64 = 0.25;
/// Space kept between two names.
const NAME_GAP_MM: f64 = 1.0;
const TITLE_MM: f64 = 6.0;
const AXIS: &str = "#666666";
const GRID: &str = "#d9d9d9";
/// Size of the scale's values, in points.
const SCALE_PT: f64 = 6.5;
/// Closest two steps of a value scale may be.
const STEP_MM: f64 = 6.0;
/// Most steps a value scale has.
const MAX_STEPS: usize = 10;
/// A legend's lines, swatches and text.
const LEGEND_MM: f64 = 4.5;
const SWATCH_MM: f64 = 2.6;
const LEGEND_PT: f64 = 7.0;
/// Most lines a legend of series takes (the series that don't fit are left out of it).
const MAX_LEGEND_LINES: usize = 3;
/// Room between a legend below the plot and the categories' names.
const LEGEND_GAP_MM: f64 = 1.0;
/// Room between a legend in a column and the plot.
const LEGEND_SIDE_GAP_MM: f64 = 2.0;

/// A chart's totals: its categories in the order they first appear, its series likewise (a
/// single one named "" without a series field, and in a pie), and each category's total in each
/// series (`None` where no row has both).
#[derive(Debug, Default)]
pub(crate) struct Table {
    pub(crate) categories: Vec<String>,
    pub(crate) series: Vec<String>,
    /// `totals[category][series]`.
    pub(crate) totals: Vec<Vec<Option<Value>>>,
    /// A scatter's totals across, likewise (empty for other charts).
    pub(crate) x: Vec<Vec<Option<Value>>>,
}

/// Values numbered in the order they first appear, at most `cap` of them.
struct Index {
    order: Vec<String>,
    at: HashMap<String, usize>,
    cap: usize,
}

impl Index {
    fn new(cap: usize) -> Self {
        Self { order: Vec::new(), at: HashMap::new(), cap }
    }

    /// The number of `key`; a new key takes the next one while there is room.
    fn of(&mut self, key: String) -> Option<usize> {
        if let Some(&i) = self.at.get(&key) {
            return Some(i);
        }
        if self.order.len() >= self.cap {
            return None;
        }
        self.at.insert(key.clone(), self.order.len());
        self.order.push(key);
        Some(self.order.len() - 1)
    }
}

/// The value fields a chart totals as its series: `value` and its `more_values` (those the data
/// has), for bars and lines with more values; else none (one value, maybe split by `series`).
pub(crate) fn value_series<'a>(el: &'a Element, rows: &RowSet) -> Vec<(&'a str, usize)> {
    let Content::Chart { chart, value, more_values, .. } = &el.content else { return Vec::new() };
    if matches!(chart, ChartKind::Pie | ChartKind::Scatter) || more_values.is_empty() {
        return Vec::new();
    }
    std::iter::once(value).chain(more_values).filter_map(|f| rows.column_index(f).map(|c| (f.as_str(), c))).take(MAX_CHART_SERIES).collect()
}

/// The totals of the chart `el` over the rows `summary` names.
pub(crate) fn table(el: &Element, rows: &RowSet, summary: &[usize]) -> Table {
    let Content::Chart { category, value, function, series, chart, x, .. } = &el.content else { return Table::default() };
    let (Some(c), Some(v)) = (rows.column_index(category), rows.column_index(value)) else { return Table::default() };
    let values = value_series(el, rows);
    if !values.is_empty() {
        return value_table(rows, summary, (c, &values), *function);
    }
    // A series field the data doesn't have splits nothing (`report.validate` says so).
    let s = series.as_deref().filter(|_| *chart != ChartKind::Pie).and_then(|f| rows.column_index(f));
    let (mut categories, mut names) = (Index::new(MAX_CHART_CATEGORIES), Index::new(MAX_CHART_SERIES));
    let mut members: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for &r in summary {
        let row = row_of(rows, r);
        let Some(ci) = categories.of(key(rows.value(row, c))) else { continue };
        let Some(si) = names.of(s.map(|s| key(rows.value(row, s))).unwrap_or_default()) else { continue };
        members.entry((ci, si)).or_default().push(r);
    }
    let total = |(c, f): (usize, AggregateFn), ci: usize, si: usize| {
        members.get(&(ci, si)).map(|rs| aggregate(f, rs.iter().map(|&r| rows.value(row_of(rows, r), c))))
    };
    let all = |column: (usize, AggregateFn)| {
        (0..categories.order.len()).map(|ci| (0..names.order.len()).map(|si| total(column, ci, si)).collect()).collect()
    };
    // A scatter's value across, totalled over the same rows by its own function or the chart's.
    let across =
        x.as_ref().filter(|_| *chart == ChartKind::Scatter).and_then(|x| rows.column_index(&x.value).map(|c| (c, x.function.unwrap_or(*function))));
    Table { totals: all((v, *function)), x: across.map(all).unwrap_or_default(), categories: categories.order, series: names.order }
}

/// The totals of several value fields (`values`, each a series named by its field) for each
/// category of column `c`: every series has a total where the category has rows.
fn value_table(rows: &RowSet, summary: &[usize], (c, values): (usize, &[(&str, usize)]), function: AggregateFn) -> Table {
    let mut categories = Index::new(MAX_CHART_CATEGORIES);
    let mut members: Vec<Vec<usize>> = Vec::new();
    for &r in summary {
        let Some(ci) = categories.of(key(rows.value(row_of(rows, r), c))) else { continue };
        if members.len() <= ci {
            members.resize_with(ci + 1, Vec::new);
        }
        if let Some(m) = members.get_mut(ci) {
            m.push(r);
        }
    }
    let total = |rs: &[usize], v: usize| Some(aggregate(function, rs.iter().map(|&r| rows.value(row_of(rows, r), v))));
    let totals = members.iter().map(|rs| values.iter().map(|(_, v)| total(rs, *v)).collect()).collect();
    Table { categories: categories.order, series: values.iter().map(|(f, _)| (*f).to_owned()).collect(), totals, x: Vec::new() }
}

/// The totals of a chart's line (its field, totalled by its own function or the chart's) for
/// each of `categories` (keys, as `table` has them): `None` where the category has no row. Empty
/// without a line, in a pie, or when the data has no such field.
fn line_table(el: &Element, rows: &RowSet, summary: &[usize], categories: &[String]) -> Vec<Option<Value>> {
    let Content::Chart { chart, category, function, line: Some(line), .. } = &el.content else { return Vec::new() };
    let (Some(c), Some(v)) = (rows.column_index(category), rows.column_index(&line.value)) else { return Vec::new() };
    if !matches!(chart, ChartKind::Bar | ChartKind::Line) {
        return Vec::new();
    }
    let at: HashMap<&str, usize> = categories.iter().enumerate().map(|(i, k)| (k.as_str(), i)).collect();
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); categories.len()];
    for &r in summary {
        if let Some(m) = at.get(key(rows.value(row_of(rows, r), c)).as_str()).and_then(|&i| members.get_mut(i)) {
            m.push(r);
        }
    }
    let function = line.function.unwrap_or(*function);
    members.iter().map(|rs| (!rs.is_empty()).then(|| aggregate(function, rs.iter().map(|&r| rows.value(row_of(rows, r), v))))).collect()
}

/// What the viewer's filters keep of a highlighted chart's categories and series: the chart shows
/// them all and fades what is left out (the chart a filter was picked from, as dashboards
/// highlight it).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Kept<'a> {
    pub(crate) categories: Option<&'a [String]>,
    pub(crate) series: Option<&'a [String]>,
}

impl Kept<'_> {
    /// Whether the part of category `category` in series `series` is kept (else it is faded).
    fn keeps(&self, category: &str, series: &str) -> bool {
        self.keeps_category(category) && self.series.is_none_or(|values| values.iter().any(|k| k == series))
    }

    /// Whether category `category` is kept (a chart's line, which no series filter splits).
    fn keeps_category(&self, category: &str) -> bool {
        self.categories.is_none_or(|values| values.iter().any(|k| k == category))
    }
}

/// A total as a number and as written.
type Point = Option<(f64, String)>;

/// The categories a chart draws (those with at least one number), with their totals per series,
/// and its line's total in each (empty without a line).
struct Grid<'a> {
    categories: Vec<&'a str>,
    series: &'a [String],
    cells: Vec<Vec<Point>>,
    line: Vec<Point>,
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
        chart: None,
        angle: None,
    }
}

fn shape(x: f64, y: f64, w: f64, h: f64, shape: Shape) -> Item {
    Item {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        style: TextStyle::default(),
        text: String::new(),
        shape: Some(shape),
        cell: None,
        pick: None,
        chart: None,
        angle: None,
    }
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

/// `colour`, or faded when the viewer's filter leaves its part out.
fn shade(colour: &str, kept: bool) -> String {
    if kept { colour.to_owned() } else { faded(colour) }
}

/// The colour of series `i`.
fn colour_of(i: usize) -> &'static str {
    PALETTE.get(i % PALETTE.len()).copied().unwrap_or("#3b6ea8")
}

/// The chart of `el` in `area` (its box's top-left corner on the page, and its width): its
/// frame, holding its totals, then the items drawing it. With `kept`, the chart shows every
/// category and series and fades those the viewer's filters leave out.
pub(crate) fn draw(el: &Element, rows: &RowSet, summary: &[usize], area: (f64, f64, f64), locale: &LocaleStyle, kept: Kept<'_>) -> Vec<Item> {
    let Content::Chart { chart: kind, title, category, value, axis, hide_values, series, stacked, percent, legend: legend_at, line, x, .. } =
        &el.content
    else {
        return Vec::new();
    };
    let (x0, mut top, w) = area;
    let bottom = area.1 + el.height_mm;
    let mut items = Vec::new();
    if let Some(t) = title.as_ref().filter(|t| !t.is_empty()) {
        items.push(text((x0, top, w, TITLE_MM - 1.0), (9.0, Align::Center, true), t.clone()));
        top += TITLE_MM;
    }
    let data = table(el, rows, summary);
    let write = |v: &Value| v.as_f64().map(|n| (n, format::write(v, el.format.as_ref(), locale)));
    // A line over the bars or lines, on its own scale: its totals written in its own format.
    let line_totals = line_table(el, rows, summary, &data.categories);
    let line = line.as_ref().filter(|_| !line_totals.is_empty());
    let line_format = line.and_then(|l| l.format.as_ref());
    let write_line = |v: &Value| v.as_f64().map(|n| (n, format::write(v, line_format, locale)));
    let mut grid = Grid { categories: Vec::new(), series: &data.series, cells: Vec::new(), line: Vec::new() };
    for (i, (name, totals)) in data.categories.iter().zip(&data.totals).enumerate() {
        let cells: Vec<Point> = totals.iter().map(|t| t.as_ref().and_then(write)).collect();
        let over = line_totals.get(i).and_then(Option::as_ref).and_then(write_line);
        if cells.iter().any(Option::is_some) || over.is_some() {
            grid.categories.push(name);
            grid.cells.push(cells);
            if line.is_some() {
                grid.line.push(over);
            }
        }
    }
    // The series: several value fields, else a field's values (`split`), else one unnamed.
    let by_values = !value_series(el, rows).is_empty();
    let split = series.as_deref().filter(|f| !by_values && *kind != ChartKind::Pie && rows.column_index(f).is_some());
    let several = by_values || split.is_some();
    let mut totals = ChartData {
        kind: *kind,
        title: title.clone().filter(|t| !t.is_empty()),
        category: category.clone(),
        value: value.clone(),
        series_field: split.map(str::to_owned),
        categories: Vec::new(),
        // As shown: a blank category or series is called by the locale's word.
        series: grid.series.iter().map(|s| if split.is_some() { named(s, locale.blank).to_owned() } else { s.clone() }).collect(),
        totals: Vec::new(),
        series_colours: grid.series.iter().enumerate().map(|(j, s)| shade(colour_of(j), kept.series.is_none_or(|k| k.contains(s)))).collect(),
        colours: Vec::new(),
        format: el.format.clone(),
        axis: *axis,
        values: !hide_values,
        stacked: *stacked && several && *kind != ChartKind::Scatter,
        percent: *percent && *stacked && several && *kind == ChartKind::Bar,
        legend: *legend_at,
        line: None,
        x: None,
    };
    match kind {
        ChartKind::Scatter => {
            let x_format = x.as_ref().and_then(|x| x.format.as_ref());
            let across = |v: &Value| v.as_f64().map(|n| (n, format::write(v, x_format, locale)));
            let dots = scatter::dots(&data.categories, (&data.totals, &data.x), (&write, &across));
            scatter_totals(&mut totals, &dots, (&data.series, x.as_deref()), (kept, locale.blank));
            let mut area = (x0, top, w, bottom - top);
            if let Some(field) = split {
                let entries: Vec<Entry> = grid
                    .series
                    .iter()
                    .enumerate()
                    .map(|(j, s)| Entry {
                        label: named(s, locale.blank).to_owned(),
                        colour: shade(colour_of(j), kept.series.is_none_or(|k| k.contains(s))),
                        pick: Some(Pick { field: field.to_owned(), value: s.clone(), choices: None }),
                        line: false,
                    })
                    .collect();
                area = legend(&mut items, &entries, legend_at.unwrap_or(LegendPosition::Top), area);
            }
            let fields = (x.as_ref().map_or("", |x| x.value.as_str()), value.as_str());
            let scales = axis.then_some(scatter::Scales { formats: (x_format, el.format.as_ref()), locale, fields });
            let style = scatter::Style { field: category, series: grid.series, kept, scales, names: !hide_values, blank: locale.blank };
            scatter::draw(&mut items, &dots, &style, area);
        }
        ChartKind::Pie => {
            let values: Vec<(String, f64, String)> = grid
                .categories
                .iter()
                .zip(&grid.cells)
                .filter_map(|(c, cells)| cells.first().cloned().flatten().map(|(n, t)| ((*c).to_owned(), n, t)))
                .collect();
            let side = legend_at.unwrap_or(LegendPosition::Right);
            pie(&mut items, &values, (category, kept.categories, locale.blank), side, (x0, top, w, bottom - top));
            // The wedges: the totals above zero, each in its own colour.
            for (i, (name, v, _)) in values.iter().filter(|v| v.1 > 0.0).enumerate() {
                totals.categories.push(named(name, locale.blank).to_owned());
                totals.totals.push(vec![Some(*v)]);
                totals.colours.push(vec![shade(colour_of(i), kept.categories.is_none_or(|k| k.iter().any(|c| c == name)))]);
            }
            totals.series = vec![String::new()];
            totals.series_colours = vec![colour_of(0).to_owned()];
        }
        ChartKind::Bar | ChartKind::Line => {
            for (name, cells) in grid.categories.iter().zip(&grid.cells) {
                totals.categories.push(named(name, locale.blank).to_owned());
                totals.totals.push(cells.iter().map(|c| c.as_ref().map(|c| c.0)).collect());
                let colour = |(j, s): (usize, &String)| shade(colour_of(j), kept.keeps(name, s));
                totals.colours.push(grid.series.iter().enumerate().map(colour).collect());
            }
            // The line takes the colour after the series'.
            let line_colour = colour_of(grid.series.len());
            totals.line = line.map(|l| LineData {
                value: l.value.clone(),
                totals: grid.line.iter().map(|p| p.as_ref().map(|p| p.0)).collect(),
                colour: line_colour.to_owned(),
                colours: grid.categories.iter().map(|c| shade(line_colour, kept.keeps_category(c))).collect(),
                format: line_format.cloned(),
            });
            let mut area = (x0, top, w, bottom - top);
            if several || line.is_some() {
                let mut entries: Vec<Entry> = grid
                    .series
                    .iter()
                    .enumerate()
                    .map(|(j, s)| Entry {
                        // One series without a split is the value's.
                        label: if several { named(s, locale.blank).to_owned() } else { value.clone() },
                        colour: shade(colour_of(j), kept.series.is_none_or(|k| k.contains(s))),
                        pick: split.map(|f| Pick { field: f.to_owned(), value: s.clone(), choices: None }),
                        line: *kind == ChartKind::Line,
                    })
                    .collect();
                if let Some(l) = line {
                    entries.push(Entry { label: l.value.clone(), colour: line_colour.to_owned(), pick: None, line: true });
                }
                area = legend(&mut items, &entries, legend_at.unwrap_or(LegendPosition::Top), area);
            }
            // 100 %: each part as its share of the category's parts (their sizes, below zero too).
            let format = if totals.percent {
                shares(&mut grid.cells, locale);
                Some(&PERCENT)
            } else {
                el.format.as_ref()
            };
            let write_total = |v: f64| format::write(&Value::Number(v), el.format.as_ref(), locale);
            let style = Axes {
                kind: *kind,
                field: category,
                kept,
                scale: axis.then_some((format, locale)),
                values: !hide_values,
                stacked: totals.stacked,
                total: (totals.stacked && !totals.percent).then_some(&write_total as &dyn Fn(f64) -> String),
                blank: locale.blank,
                line: line.map(|_| Over { colour: line_colour, format: line_format }),
            };
            axes(&mut items, &grid, &style, area);
        }
    }
    for it in &mut items {
        it.chart = Some(ChartPart::Drawn);
    }
    let mut frame = text((x0, area.1, w, el.height_mm), (el.style.size_pt, Align::Left, false), String::new());
    frame.chart = Some(ChartPart::Frame(Box::new(totals)));
    items.insert(0, frame);
    items
}

/// A scatter's frame: its categories with a point (as shown), the totals up and across where
/// they have one, their colours (faded where the viewer's filters leave them out; `series`: the
/// series' keys).
fn scatter_totals(
    totals: &mut ChartData,
    dots: &[scatter::Dot<'_>],
    (series, x): (&[String], Option<&reportcraft_model::ChartValue>),
    (kept, blank): (Kept<'_>, &str),
) {
    let mut across: Vec<Vec<Option<f64>>> = Vec::new();
    let mut last: Option<&str> = None;
    for d in dots {
        if last != Some(d.category) {
            totals.categories.push(named(d.category, blank).to_owned());
            totals.totals.push(vec![None; series.len()]);
            across.push(vec![None; series.len()]);
            totals.colours.push(series.iter().enumerate().map(|(j, s)| shade(colour_of(j), kept.keeps(d.category, s))).collect());
            last = Some(d.category);
        }
        if let Some(cell) = totals.totals.last_mut().and_then(|r| r.get_mut(d.series)) {
            *cell = Some(d.y.0);
        }
        if let Some(cell) = across.last_mut().and_then(|r| r.get_mut(d.series)) {
            *cell = Some(d.x.0);
        }
    }
    totals.x = x.map(|x| ScatterX { value: x.value.clone(), totals: across, format: x.format.clone() });
}

/// A rectangle on the page: left, top, width, height (mm).
type Area = (f64, f64, f64, f64);

/// Where a legend entry goes: its swatch's left edge, its line (or its line's top) and its
/// text's width; `None` for an entry left out.
type Placed<Y> = Vec<Option<(f64, Y, f64)>>;

/// Where a legend's entries flowing side by side go, `w` wide from `x0`: each one's left edge,
/// line and text width (`None` for those left out: at most three lines, and half of `h`), and
/// how many lines they take.
fn flow(texts: &[&str], (x0, w, h): (f64, f64, f64)) -> (Placed<usize>, usize) {
    let (mut x, mut line, mut lines) = (x0, 0usize, 0usize);
    let mut placed = vec![None; texts.len()];
    for (i, t) in texts.iter().enumerate() {
        let label_w = measure::width_mm(t, LEGEND_PT, false) + 0.5;
        let entry = SWATCH_MM + 1.0 + label_w;
        if x > x0 && x + entry > x0 + w {
            (x, line) = (x0, line + 1);
        }
        if line >= MAX_LEGEND_LINES || (line + 1) as f64 * LEGEND_MM > h / 2.0 {
            break;
        }
        let room = (x0 + w - x - SWATCH_MM - 1.0).max(0.0);
        if let Some(p) = placed.get_mut(i) {
            *p = Some((x, line, label_w.min(room)));
        }
        x += entry + 3.0;
        lines = line + 1;
    }
    (placed, lines)
}

/// How wide a column legend of `texts` is: its widest entry, at most `max`.
fn column_width(texts: &[&str], max: f64) -> f64 {
    texts.iter().map(|t| SWATCH_MM + 1.0 + measure::width_mm(t, LEGEND_PT, false) + 0.5).fold(0.0, f64::max).min(max)
}

/// Where a legend's entries in a column go: one per line from (`x`, `top`), `w` wide, as many as
/// fit in `h` (the rest left out).
fn column(texts: &[&str], (x, top, w, h): Area) -> Placed<f64> {
    (0..texts.len())
        .map(|i| {
            let y = top + i as f64 * LEGEND_MM;
            (y + LEGEND_MM - 0.5 <= top + h).then_some((x, y, (w - SWATCH_MM - 1.0).max(0.0)))
        })
        .collect()
}

/// Where a legend of `texts` on `side` of `area` puts its entries (each swatch's left edge, its
/// line's top and its text's width; `None` for those left out), and the room it leaves: side by
/// side above or below, or in a column left or right at most a third of the width.
fn place_legend(texts: &[&str], side: LegendPosition, (x0, top, w, h): Area) -> (Placed<f64>, Area) {
    match side {
        LegendPosition::Top | LegendPosition::Bottom => {
            let (placed, lines) = flow(texts, (x0, w, h));
            let taken = lines as f64 * LEGEND_MM;
            let below = side == LegendPosition::Bottom;
            let y0 = if below { top + h - taken } else { top };
            let placed = placed.into_iter().map(|p| p.map(|(x, line, tw)| (x, y0 + line as f64 * LEGEND_MM, tw))).collect();
            let gap = if below && lines > 0 { LEGEND_GAP_MM } else { 0.0 };
            let rest = if below { (x0, top, w, (h - taken - gap).max(0.0)) } else { (x0, top + taken, w, (h - taken).max(0.0)) };
            (placed, rest)
        }
        LegendPosition::Left | LegendPosition::Right => {
            let cw = column_width(texts, w / 3.0);
            let rest_w = (w - cw - LEGEND_SIDE_GAP_MM).max(0.0);
            if side == LegendPosition::Left {
                (column(texts, (x0, top, cw, h)), (x0 + w - rest_w, top, rest_w, h))
            } else {
                (column(texts, (x0 + w - cw, top, cw, h)), (x0, top, rest_w, h))
            }
        }
        LegendPosition::Hidden => (vec![None; texts.len()], (x0, top, w, h)),
    }
}

/// A legend entry: what it says, its colour, what a click on it filters on (a series when they
/// are a field's values), and whether it stands for a line (a stroke through a point) rather
/// than bars or a wedge (a square).
struct Entry {
    label: String,
    colour: String,
    pick: Option<Pick>,
    line: bool,
}

/// A legend entry at `at` (its swatch's left edge, its line's top, its text's width): its
/// swatch, then its label, both picking what it picks.
fn legend_entry(items: &mut Vec<Item>, (x, y, text_w): (f64, f64, f64), entry: &Entry) {
    let first = items.len();
    if entry.line {
        let mid = y + 0.8 + SWATCH_MM / 2.0;
        items.push(shape(x, mid, SWATCH_MM, 0.0, Shape::Line { thickness_mm: 0.5, color: entry.colour.clone() }));
        items.push(filled(x + SWATCH_MM / 2.0 - 0.6, mid - 0.6, 1.2, 1.2, &entry.colour));
    } else {
        items.push(filled(x, y + 0.8, SWATCH_MM, SWATCH_MM, &entry.colour));
    }
    items.push(text((x + SWATCH_MM + 1.0, y, text_w, LEGEND_MM - 0.5), (LEGEND_PT, Align::Left, false), entry.label.clone()));
    if let Some(pick) = &entry.pick {
        for it in items.iter_mut().skip(first) {
            it.pick = Some(pick.clone());
        }
    }
}

/// A legend of `entries` on `side` of `area` (above the plot by default; those that don't fit
/// are left out of it). Returns the room left for the plot.
fn legend(items: &mut Vec<Item>, entries: &[Entry], side: LegendPosition, area: Area) -> Area {
    let texts: Vec<&str> = entries.iter().map(|e| e.label.as_str()).collect();
    let (placed, rest) = place_legend(&texts, side, area);
    for (entry, at) in entries.iter().zip(placed) {
        if let Some(at) = at {
            legend_entry(items, at, entry);
        }
    }
    rest
}

/// Marks the items from `first` on as picking `field` = `value` (a click filters on that category).
fn pick_from(items: &mut [Item], first: usize, field: &str, value: &str) {
    for it in items.iter_mut().skip(first) {
        it.pick = Some(Pick { field: field.to_owned(), value: value.to_owned(), choices: None });
    }
}

/// How bars or lines are drawn.
struct Axes<'a> {
    kind: ChartKind,
    /// The category field (what a click on a bar or point filters on).
    field: &'a str,
    /// What the viewer's filters keep, when the chart is highlighted.
    kept: Kept<'a>,
    /// A value scale on the left, written in the values' format and the report's locale.
    scale: Option<(Option<&'a Format>, &'a LocaleStyle)>,
    /// Each total written over its bar or point (inside its part, stacked).
    values: bool,
    /// The series stacked in one bar per category.
    stacked: bool,
    /// Stacked bars with their values written: each stack's total written over it, as this
    /// writes it.
    total: Option<&'a dyn Fn(f64) -> String>,
    /// What a blank category is called under its bars or points.
    blank: &'a str,
    /// A line over the bars or lines, on its own scale on the right.
    line: Option<Over<'a>>,
}

/// A chart's line over its bars or lines: its colour, and its totals' format (its scale's).
struct Over<'a> {
    colour: &'a str,
    format: Option<&'a Format>,
}

/// The format of a 100 % chart's shares and scale.
const PERCENT: Format = Format::Percent { decimals: 0 };

/// Each category's totals as their shares of the category's parts (the sum of their sizes), as
/// percentages, for bars stacked to 100 %.
fn shares(cells: &mut [Vec<Point>], locale: &LocaleStyle) {
    for row in cells {
        let whole: f64 = row.iter().flatten().map(|c| c.0.abs()).sum();
        if !(whole > 0.0 && whole.is_finite()) {
            continue;
        }
        for (v, shown) in row.iter_mut().flatten() {
            *v /= whole;
            *shown = format::write(&Value::Number(*v), Some(&PERCENT), locale);
        }
    }
}

/// The lowest and highest values the plot shows, zero included: the totals, or the stacks'
/// ends (the sums of the parts above zero, and of those below).
fn range(grid: &Grid<'_>, stacked: bool) -> (f64, f64) {
    let (mut lo, mut hi) = (0.0_f64, 0.0_f64);
    for cells in &grid.cells {
        let numbers = || cells.iter().flatten().map(|c| c.0);
        if stacked {
            lo = lo.min(numbers().filter(|v| *v < 0.0).sum());
            hi = hi.max(numbers().filter(|v| *v > 0.0).sum());
        } else {
            lo = numbers().fold(lo, f64::min);
            hi = numbers().fold(hi, f64::max);
        }
    }
    (lo, hi)
}

/// A value scale over `lo..hi` (zero included): its first and last value and the step between,
/// each a whole number of steps of 1, 2, 2.5 or 5 times a power of ten, at most `most` steps
/// (one more when the ends fall between steps). `None` when the values aren't finite.
pub(crate) fn steps(lo: f64, hi: f64, most: usize) -> Option<(f64, f64, f64)> {
    round_steps(lo.min(0.0), hi.max(0.0), most)
}

/// A value scale over `lo..hi` as they are, zero not added (a scatter's): as `steps`, around a
/// single value a tenth of it (at least 1) either side.
pub(crate) fn data_steps(lo: f64, hi: f64, most: usize) -> Option<(f64, f64, f64)> {
    let half = if hi > lo { 0.0 } else { lo.abs().max(1.0) / 10.0 };
    round_steps(lo - half, hi + half, most)
}

/// A value scale over `lo..hi` in round steps, at most `most` of them (one more when the ends
/// fall between steps).
fn round_steps(lo: f64, hi: f64, most: usize) -> Option<(f64, f64, f64)> {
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

/// A scale over `lo..hi` (zero included) in exactly `n` steps of 1, 2, 2.5 or 5 times a power of
/// ten, starting on a whole number of steps: a line's scale on the right, sharing the gridlines of
/// the scale on the left. `None` when the values aren't finite or no such scale holds them (one
/// step, and values either side of zero).
pub(crate) fn aligned_steps(lo: f64, hi: f64, n: usize) -> Option<(f64, f64, f64)> {
    let (lo, hi) = (lo.min(0.0), hi.max(0.0));
    let span = if hi > lo { hi - lo } else { 1.0 };
    let raw = span / n as f64;
    if n == 0 || !raw.is_finite() || raw <= 0.0 {
        return None;
    }
    let mut power = 10f64.powf(raw.log10().floor());
    // Steps from the smallest that could do; two powers of ten more always do with two steps.
    for _ in 0..4 {
        for m in [1.0, 2.0, 2.5, 5.0] {
            let step = m * power;
            if step < raw * (1.0 - 1e-9) {
                continue;
            }
            let start = (lo / step + 1e-9).floor() * step;
            let end = start + step * n as f64;
            if end >= hi - step * 1e-9 {
                return (start.is_finite() && end.is_finite()).then_some((start, end, step));
            }
        }
        power *= 10.0;
    }
    None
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

/// Where a plot goes above its categories' names, and its value scale.
struct Frame {
    /// The top of the names, and the plot's bottom and height.
    names_y: f64,
    plot_bottom: f64,
    plot_h: f64,
    /// The lowest and highest values the plot shows, and the scale's values (bottom up).
    lo: f64,
    hi: f64,
    scale: Vec<(f64, String)>,
    /// The width the scale takes on the left.
    room: f64,
    /// The line's scale on the right, when the chart has a line.
    right: Option<Right>,
}

impl Frame {
    /// The width the scales take, left and right.
    fn rooms(&self) -> f64 {
        self.room + self.right.as_ref().map_or(0.0, |r| r.room)
    }
}

/// A line's scale on the right: the lowest and highest values the plot shows of it, its values
/// as written (none without a value scale), and the width they take.
struct Right {
    lo: f64,
    hi: f64,
    scale: Vec<(f64, String)>,
    room: f64,
}

/// The scale of a chart's line (`points`) on the right: its range (zero included) in as many
/// steps as the value scale on the left (`intervals`: its steps, and the most it could take),
/// so that they share its gridlines, written in the line's format; without a value scale, its
/// range alone, nothing written.
fn right_scale(points: &[Point], over: &Over<'_>, locale: Option<&LocaleStyle>, intervals: Option<(usize, usize)>, w: f64) -> Right {
    let numbers = || points.iter().flatten().map(|p| p.0).filter(|v| v.is_finite());
    let (lo, hi) = (numbers().fold(0.0_f64, f64::min), numbers().fold(0.0_f64, f64::max));
    let alone = Right { lo, hi: if hi > lo { hi } else { lo + 1.0 }, scale: Vec::new(), room: 0.0 };
    let (Some(locale), Some((n, most))) = (locale, intervals) else { return alone };
    // Steps of its own when no scale of `n` steps holds it.
    let Some(range) = aligned_steps(lo, hi, n).or_else(|| steps(lo, hi, most)) else { return alone };
    let places = decimals(range.2);
    let scale = ticks(range, |v| format::scale(v, places, over.format, locale));
    let widest = scale.iter().map(|(_, t)| measure::width_mm(t, SCALE_PT, false)).fold(0.0, f64::max);
    Right { lo: range.0, hi: range.1, scale, room: (widest + 1.5).min(w / 3.0) }
}

/// The frame of a plot in the box `(top, w, h)` whose names take `names_h` at the bottom. `None`
/// when the box leaves no room for a plot.
fn frame(grid: &Grid<'_>, style: &Axes<'_>, (top, w, h): (f64, f64, f64), names_h: f64) -> Option<Frame> {
    let (mut lo, mut hi) = range(grid, style.stacked);
    // The categories' names along the bottom, and above them room for the totals written under
    // the bars that go below zero.
    let names_y = top + h - names_h;
    let plot_top = top + LABEL_MM;
    // (Stacked, only the stacks' totals are written outside them.)
    let outside = style.values && (!style.stacked || style.total.is_some());
    let plot_bottom = if outside && lo < 0.0 { names_y - LABEL_MM } else { names_y };
    let plot_h = plot_bottom - plot_top;
    if plot_h <= 1.0 || w <= 2.0 {
        return None;
    }
    let mut scale = Vec::new();
    let mut intervals = None;
    if let Some((format, locale)) = style.scale {
        let most = ((plot_h / STEP_MM).floor() as usize).clamp(1, MAX_STEPS);
        if let Some(range) = steps(lo, hi, most) {
            let places = decimals(range.2);
            scale = ticks(range, |v| format::scale(v, places, format, locale));
            (lo, hi) = (range.0, range.1);
            intervals = Some((scale.len().saturating_sub(1), most));
        }
    }
    // The scale's values take the room their longest one needs, at most a third of the chart.
    let widest = scale.iter().map(|(_, t)| measure::width_mm(t, SCALE_PT, false)).fold(0.0, f64::max);
    let room = if scale.is_empty() { 0.0 } else { (widest + 1.5).min(w / 3.0) };
    let right = style.line.as_ref().map(|over| right_scale(&grid.line, over, style.scale.map(|s| s.1), intervals, w));
    Some(Frame { names_y, plot_bottom, plot_h, lo, hi, scale, room, right })
}

/// Bars or lines over a zero baseline, with a category below each and its totals above, and a
/// value scale on the left when asked. Names too wide for their slot take two lines, else are
/// tilted; when the slots are too narrow even for that, only every few categories' names are
/// written.
fn axes(items: &mut Vec<Item>, grid: &Grid<'_>, style: &Axes<'_>, (x0, top, w, h): (f64, f64, f64, f64)) {
    let Some(one) = frame(grid, style, (top, w, h), LABEL_MM) else { return };
    let count = grid.categories.len().max(1) as f64;
    // The categories' names as written under them (their keys pick and fade them).
    let shown: Vec<&str> = grid.categories.iter().map(|c| named(c, style.blank)).collect();
    let mut names = names_fit(&shown, (w - one.rooms()) / count);
    let names_h = names_height(&shown, &mut names, h);
    let frame = match (names_h > LABEL_MM).then(|| frame(grid, style, (top, w, h), names_h)).flatten() {
        Some(taller) => taller,
        None => {
            names.lines = 1;
            names.tilt = None;
            one
        }
    };
    let Frame { names_y, plot_bottom, plot_h, lo, hi, scale, room, right } = frame;
    let span = if hi > lo { hi - lo } else { 1.0 };
    let ypos = |v: f64| plot_bottom - (v - lo) / span * plot_h;
    let chart = (x0, x0 + w);
    let right_room = right.as_ref().map_or(0.0, |r| r.room);
    // Tilted names hang to the left of their category: the scale and the plot move right as far
    // as the first one needs, and the names are spaced again over the narrower slots.
    let indent = match (names.tilt, shown.first()) {
        (Some(longest), Some(first)) => tilt_indent(first, longest, (room, w - room - right_room, count), w),
        _ => 0.0,
    };
    if indent > 0.0 {
        names.every = tilted_every(shown.len(), (w - indent - room - right_room) / count);
    }
    let (x0, w) = (x0 + indent + room, w - indent - room - right_room);
    // The line's own scale, its values written right of the plot.
    let (lo2, span2) = right.as_ref().map_or((0.0, 1.0), |r| (r.lo, if r.hi > r.lo { r.hi - r.lo } else { 1.0 }));
    let ypos2 = |v: f64| plot_bottom - (v - lo2) / span2 * plot_h;
    let line_h = measure::line_mm(SCALE_PT);
    for (v, label) in &scale {
        let y = ypos(*v);
        items.push(text((x0 - room, y - line_h / 2.0, room - 1.0, line_h), (SCALE_PT, Align::Right, false), label.clone()));
        if v.abs() > span * 1e-9 {
            items.push(shape(x0, y, w, 0.0, Shape::Line { thickness_mm: 0.1, color: GRID.into() }));
        }
    }
    if let Some(r) = &right {
        for (v, label) in &r.scale {
            items.push(text((x0 + w + 1.0, ypos2(*v) - line_h / 2.0, r.room - 1.0, line_h), (SCALE_PT, Align::Left, false), label.clone()));
        }
    }
    let plot = Plot { x0, slot: w / count, base: ypos(0.0), ypos: &ypos };
    let over = Plot { x0, slot: w / count, base: ypos2(0.0), ypos: &ypos2 };
    items.push(shape(x0, plot.base, w, 0.0, Shape::Line { thickness_mm: 0.2, color: AXIS.into() }));
    if names.every > 1 && names.tilt.is_none() {
        names.first = first_name(&shown, names, &plot, chart.0);
    }
    let mut lines = Lines { last: vec![None; grid.series.len()], over: None, segments: Vec::new() };
    for (i, (label, cells)) in grid.categories.iter().zip(&grid.cells).enumerate() {
        let first = items.len();
        match style.kind {
            ChartKind::Bar if style.stacked => stack(items, (i, label, cells), grid.series, style, &plot),
            ChartKind::Bar => side_by_side(items, (i, label, cells), grid.series, style, &plot),
            _ => points(items, (i, label, cells), grid.series, &mut lines, style, &plot),
        }
        if let Some(line) = &style.line {
            over_point(items, (i, first, label, grid.line.get(i).and_then(Option::as_ref)), &mut lines, (line, style), &over);
        }
        name(items, (i, named(label, style.blank)), (names, chart, names_y), &plot);
        pick_from(items, first, style.field, label);
        // Not the segments from the previous points: they belong to two categories.
        for k in lines.segments.drain(..) {
            if let Some(it) = items.get_mut(k) {
                it.pick = None;
            }
        }
    }
}

/// How the categories' names are written under the plot: every `every`-th category's name (1:
/// each one) from the `first`, on at most `lines` lines; tilted, each at most `tilt` long.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Names {
    every: usize,
    first: usize,
    lines: usize,
    tilt: Option<f64>,
}

impl Names {
    fn level(every: usize, lines: usize) -> Self {
        Names { every, first: 0, lines, tilt: None }
    }
}

/// The room across a tilted name takes from the next: its line's height, measured level.
fn tilt_slot() -> f64 {
    measure::line_mm(NAME_PT) / TILT_DEG.to_radians().sin()
}

/// A tilted name's box: its text's width and a hair, so that no writer clips its last letter.
fn tilted_width(text: &str) -> f64 {
    measure::width_mm(text, NAME_PT, false) + TILT_PAD_MM
}

/// Every how many of `count` slots `slot` wide a tilted name is written: as often as each has
/// its line's room across.
fn tilted_every(count: usize, slot: f64) -> usize {
    (1..=count).find(|&k| slot * k as f64 >= tilt_slot()).unwrap_or(count.max(1))
}

/// How far a plot moves right so that its first tilted name (`first`, cut to `longest`) hangs
/// inside the chart: what it needs left of its category beyond the scale's width `room` and half
/// a slot, the slots being `count` in `plot_w` less the move; at most `TILT_INDENT_SHARE` of the
/// chart's width `w`.
fn tilt_indent(first: &str, longest: f64, (room, plot_w, count): (f64, f64, f64), w: f64) -> f64 {
    let (sin, cos) = TILT_DEG.to_radians().sin_cos();
    let need = tilted_width(first).min(longest) * cos + measure::line_mm(NAME_PT) * sin / 2.0;
    // indent + room + (plot_w - indent) / count / 2 = need.
    let half = 1.0 / (2.0 * count.max(1.0));
    ((need - room - plot_w * half) / (1.0 - half) + 0.01).clamp(0.0, w * TILT_INDENT_SHARE)
}

/// How names fit under slots `slot` wide: on one line when they all do; else on two lines, cut
/// between words, when they all fit whole or the slots are `TWO_LINES_MM` wide; else tilted, each
/// slot taking one when there is room across for its line, else every few. Short names that fit
/// level every few categories, as many as would tilted, stay level.
fn names_fit(names: &[&str], slot: f64) -> Names {
    let fit = |every: usize, lines: usize| {
        let room = slot * every as f64 - NAME_GAP_MM;
        names.iter().step_by(every).all(|n| {
            let wrapped = words(n, room);
            wrapped.len() <= lines && wrapped.iter().all(|l| measure::width_mm(l, NAME_PT, false) <= room)
        })
    };
    if fit(1, 1) {
        return Names::level(1, 1);
    }
    if fit(1, 2) || slot >= TWO_LINES_MM {
        return Names::level(1, 2);
    }
    let tilted = tilted_every(names.len(), slot);
    match (2..=tilted).find(|&k| fit(k, 1)) {
        Some(every) => Names::level(every, 1),
        None => Names { tilt: Some(f64::INFINITY), ..Names::level(tilted, 1) },
    }
}

/// The height the names take under a plot of a chart `h` high; tilted, it sets how long a name
/// may be (`Names::tilt`): the longest written, up to `TILT_SHARE` of the chart.
fn names_height(names: &[&str], fit: &mut Names, h: f64) -> f64 {
    let Some(_) = fit.tilt else { return LABEL_MM + fit.lines.saturating_sub(1) as f64 * measure::line_mm(NAME_PT) };
    let (sin, cos) = TILT_DEG.to_radians().sin_cos();
    let line = measure::line_mm(NAME_PT);
    let most = ((h * TILT_SHARE).max(LABEL_MM) - 0.5 - line * cos) / sin;
    let longest = names.iter().step_by(fit.every.max(1)).map(|n| tilted_width(n)).fold(0.0, f64::max).min(most.max(0.0));
    fit.tilt = Some(longest);
    0.5 + longest * sin + line * cos
}

/// `name`'s words on lines `room` wide (a word wider than that alone on its line).
fn words(name: &str, room: f64) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in name.split_whitespace() {
        match lines.last_mut() {
            Some(line) if measure::width_mm(&format!("{line} {word}"), NAME_PT, false) <= room => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}

/// The lines `name` is written on in a box `room` wide: cut between words onto at most `lines`
/// lines; a line still too wide (a long word), or the last when the name needs more lines, is
/// shortened with "…".
fn name_lines(name: &str, room: f64, lines: usize) -> Vec<String> {
    let mut out = words(name, room);
    let more = out.len() > lines.max(1);
    out.truncate(lines.max(1));
    let last = out.len().saturating_sub(1);
    for (i, line) in out.iter_mut().enumerate() {
        if (more && i == last) || measure::width_mm(line, NAME_PT, false) > room {
            *line = shortened(line, room);
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

/// `text` cut short with "…" after it to fit `room` (the ellipsis alone when nothing else fits).
fn shortened(text: &str, room: f64) -> String {
    // A name of any length is measured over what a chart could show of it.
    let mut kept: Vec<char> = text.chars().take(200).collect();
    loop {
        let candidate = format!("{}…", kept.iter().collect::<String>().trim_end());
        if kept.is_empty() || measure::width_mm(&candidate, NAME_PT, false) <= room {
            return candidate;
        }
        kept.pop();
    }
}

/// Where category `i`'s name goes: the left edge and width of its box (`every` slots centred
/// under its category), its lines, and where its text starts and ends.
fn name_box(label: &str, i: usize, names: Names, plot: &Plot<'_>) -> (f64, f64, Vec<String>, (f64, f64)) {
    let width = plot.slot * names.every as f64;
    let lines = if names.lines == 1 && names.every == 1 { vec![label.to_owned()] } else { name_lines(label, width - NAME_GAP_MM, names.lines) };
    let centre = plot.x0 + plot.slot * (i as f64 + 0.5);
    let x = if names.every == 1 { plot.x0 + plot.slot * i as f64 } else { centre - width / 2.0 };
    let widest = lines.iter().map(|l| measure::width_mm(l, NAME_PT, false)).fold(0.0, f64::max);
    (x, width, lines, (centre - widest / 2.0, centre + widest / 2.0))
}

/// The first category whose name is written when names are thinned out: the first whose name
/// stays inside the chart (`left`: its left edge) when centred under it, so that the names
/// written are evenly spaced.
fn first_name(categories: &[&str], names: Names, plot: &Plot<'_>, left: f64) -> usize {
    (0..names.every.min(categories.len())).find(|&i| categories.get(i).is_some_and(|label| name_box(label, i, names, plot).3.0 >= left)).unwrap_or(0)
}

/// Category `i`'s name tilted under its slot, starting at `y`: it ends under the category, its
/// line's end centred there, and reads up to it from the lower left; shortened to `longest`, and
/// to what stays right of the chart's left edge (`left`).
fn tilted(items: &mut Vec<Item>, (i, label): (usize, &str), (longest, left, y): (f64, f64, f64), plot: &Plot<'_>) {
    let (sin, cos) = TILT_DEG.to_radians().sin_cos();
    let line = measure::line_mm(NAME_PT);
    // The end of a turned line goes down and right of its top corner: half of it to the left
    // puts its middle under the category.
    let corner = plot.x0 + plot.slot * (i as f64 + 0.5) - line * sin / 2.0;
    let room = longest.min((corner - left) / cos).max(0.0);
    // Not a lone "…": a name with no room for a letter of it is left out.
    if tilted_width(label) > room && tilted_width("W…") > room {
        return;
    }
    let shown = if tilted_width(label) <= room { label.to_owned() } else { shortened(label, room - TILT_PAD_MM) };
    let width = tilted_width(&shown);
    let mut it = text((corner - width, y + 0.5, width, line), (NAME_PT, Align::Right, false), shown);
    it.angle = Some(TILT_DEG);
    items.push(it);
}

/// Category `i`'s name under its slot, starting at `y`. Thinned out, every few categories'
/// names from `names.first` on, each centred under its category in the room of several, and
/// only when it stays inside the chart (`chart`: its left and right edges).
fn name(items: &mut Vec<Item>, (i, label): (usize, &str), (names, chart, y): (Names, (f64, f64), f64), plot: &Plot<'_>) {
    if i < names.first || (i - names.first) % names.every != 0 {
        return;
    }
    if let Some(longest) = names.tilt {
        tilted(items, (i, label), (longest, chart.0, y), plot);
        return;
    }
    let (x, width, lines, (start, end)) = name_box(label, i, names, plot);
    if names.every > 1 && (start < chart.0 - 1e-9 || end > chart.1 + 1e-9) {
        return;
    }
    for (k, line) in lines.into_iter().enumerate() {
        let top = y + 0.5 + k as f64 * measure::line_mm(NAME_PT);
        items.push(text((x, top, width, LABEL_MM - 0.5), (NAME_PT, Align::Center, false), line));
    }
}

/// Where a plot's categories and values are drawn.
struct Plot<'a> {
    /// The plot's left edge, and the width each category takes.
    x0: f64,
    slot: f64,
    /// Where zero is, and where any value is.
    base: f64,
    ypos: &'a dyn Fn(f64) -> f64,
}

/// A total written over (or under, below zero) the bar or point that ends at `y`, in the box
/// `(x, width)`.
fn value_label(items: &mut Vec<Item>, (x, width): (f64, f64), (v, y): (f64, f64), shown: &str) {
    let value_y = if v >= 0.0 { y - LABEL_MM + 0.5 } else { y + 0.5 };
    items.push(text((x, value_y, width, LABEL_MM - 0.5), (6.5, Align::Center, false), shown.to_owned()));
}

/// Category `i`'s bars, one per series side by side across 70 % of its slot.
fn side_by_side(items: &mut Vec<Item>, (i, label, cells): (usize, &str, &[Point]), series: &[String], style: &Axes<'_>, plot: &Plot<'_>) {
    let group = plot.slot * 0.7;
    let bw = group / cells.len().max(1) as f64;
    let cx = plot.x0 + plot.slot * (i as f64 + 0.5);
    for (j, cell) in cells.iter().enumerate() {
        let Some((v, shown)) = cell else { continue };
        let name = series.get(j).map_or("", String::as_str);
        let bx = cx - group / 2.0 + bw * j as f64;
        let y = (plot.ypos)(*v);
        let colour = shade(colour_of(j), style.kept.keeps(label, name));
        items.push(filled(bx, y.min(plot.base), bw, (y - plot.base).abs(), &colour));
        if style.values {
            // One series: the total may take the category's whole slot.
            let place = if cells.len() == 1 { (plot.x0 + plot.slot * i as f64, plot.slot) } else { (bx, bw) };
            value_label(items, place, (*v, y), shown);
        }
    }
}

/// Category `i`'s bar, its series stacked from zero: those above zero upwards, those below
/// downwards, each total written inside its part when the part is tall enough.
fn stack(items: &mut Vec<Item>, (i, label, cells): (usize, &str, &[Point]), series: &[String], style: &Axes<'_>, plot: &Plot<'_>) {
    let bw = plot.slot * 0.7;
    let bx = plot.x0 + plot.slot * (i as f64 + 0.5) - bw / 2.0;
    let line_h = measure::line_mm(6.5);
    let (mut up, mut down) = (0.0, 0.0);
    for (j, cell) in cells.iter().enumerate() {
        let Some((v, shown)) = cell else { continue };
        let from = if *v >= 0.0 { up } else { down };
        let to = from + v;
        if *v >= 0.0 {
            up = to;
        } else {
            down = to;
        }
        let (ya, yb) = ((plot.ypos)(from), (plot.ypos)(to));
        let kept = style.kept.keeps(label, series.get(j).map_or("", String::as_str));
        items.push(filled(bx, ya.min(yb), bw, (ya - yb).abs(), &shade(colour_of(j), kept)));
        if style.values && (ya - yb).abs() >= line_h {
            let mut written = text((bx, (ya + yb) / 2.0 - line_h / 2.0, bw, line_h), (6.5, Align::Center, false), shown.clone());
            // White on the series' colour; dark on a faded part, which is nearly white.
            written.style.color = Some(if kept { Color(255, 255, 255) } else { Color(0x33, 0x33, 0x33) });
            items.push(written);
        }
    }
    // The stack's total (its parts added up) over its top, or under its bottom when it has no
    // part above zero.
    if let Some(write) = style.total
        && cells.iter().any(Option::is_some)
    {
        let total: f64 = cells.iter().flatten().map(|c| c.0).sum();
        let (sign, end) = if up > 0.0 || down >= 0.0 { (1.0, up) } else { (-1.0, down) };
        value_label(items, (plot.x0 + plot.slot * i as f64, plot.slot), (sign, (plot.ypos)(end)), &write(total));
    }
}

/// The lines of a chart being drawn.
struct Lines {
    /// Each series' last point (none after a category without its total), and the line's over
    /// them.
    last: Vec<Option<(f64, f64)>>,
    over: Option<(f64, f64)>,
    /// The indices of the segments drawn for the current category.
    segments: Vec<usize>,
}

/// Category `i`'s point on each series' line, joined to the series' previous point (a category
/// without a total breaks the line).
fn points(
    items: &mut Vec<Item>,
    (i, label, cells): (usize, &str, &[Point]),
    series: &[String],
    lines: &mut Lines,
    style: &Axes<'_>,
    plot: &Plot<'_>,
) {
    let cx = plot.x0 + plot.slot * (i as f64 + 0.5);
    for (j, cell) in cells.iter().enumerate() {
        let Some(last) = lines.last.get_mut(j) else { continue };
        let Some((v, shown)) = cell else {
            *last = None;
            continue;
        };
        let y = (plot.ypos)(*v);
        let colour = shade(colour_of(j), style.kept.keeps(label, series.get(j).map_or("", String::as_str)));
        join(items, (cx, y), (last, &mut lines.segments), &colour);
        if style.values {
            value_label(items, (plot.x0 + plot.slot * i as f64, plot.slot), (*v, y), shown);
        }
    }
}

/// A line's point at (`cx`, `y`) in `colour`, joined to its previous point `last` (the segment's
/// index noted in `segments`: it belongs to two categories); the point becomes the last.
fn join(items: &mut Vec<Item>, (cx, y): (f64, f64), (last, segments): (&mut Option<(f64, f64)>, &mut Vec<usize>), colour: &str) {
    if let Some((px, py)) = *last {
        segments.push(items.len());
        items.push(shape(px, py, cx - px, y - py, Shape::Line { thickness_mm: 0.5, color: colour.to_owned() }));
    }
    items.push(filled(cx - 0.6, y - 0.6, 1.2, 1.2, colour));
    *last = Some((cx, y));
}

/// Category `i`'s point on the chart's line over its bars or lines (`plot`: on the line's own
/// scale), joined to its previous point (a category without its total breaks the line). When
/// the chart writes its values, the line's total goes over its point (under it below zero), on
/// the other side when a total the category's items (from `first`) write is in the way, and is
/// left out when both sides are taken.
fn over_point(
    items: &mut Vec<Item>,
    (i, first, label, cell): (usize, usize, &str, Option<&(f64, String)>),
    lines: &mut Lines,
    (over, style): (&Over<'_>, &Axes<'_>),
    plot: &Plot<'_>,
) {
    let Some((v, shown)) = cell.filter(|c| c.0.is_finite()) else {
        lines.over = None;
        return;
    };
    let cx = plot.x0 + plot.slot * (i as f64 + 0.5);
    let y = (plot.ypos)(*v);
    join(items, (cx, y), (&mut lines.over, &mut lines.segments), &shade(over.colour, style.kept.keeps_category(label)));
    if !style.values {
        return;
    }
    let (x, w, h) = (plot.x0 + plot.slot * i as f64, plot.slot, LABEL_MM - 0.5);
    let (above, below) = ((x, y - LABEL_MM + 0.5, w, h), (x, y + 0.8, w, h));
    let sides = if *v >= 0.0 { [above, below] } else { [below, above] };
    let width = measure::width_mm(shown, 6.5, false);
    let written = items.get(first..).unwrap_or_default();
    if let Some(at) = sides.into_iter().find(|at| !overlaps(written, *at, width)) {
        items.push(text(at, (6.5, Align::Center, false), shown.clone()));
    }
}

/// Whether a text `width` wide, centred in the box `at`, would overlap one of the texts `written`
/// (where each is written in its box: centred, or against its left or right side).
fn overlaps(written: &[Item], (x, y, w, h): Area, width: f64) -> bool {
    let (left, right) = (x + (w - width) / 2.0, x + (w + width) / 2.0);
    written.iter().filter(|it| !it.text.is_empty()).any(|it| {
        let tw = measure::width_mm(&it.text, it.style.size_pt, it.style.bold).min(it.width_mm);
        let start = match it.style.align {
            Align::Left => it.x_mm,
            Align::Right => it.x_mm + it.width_mm - tw,
            _ => it.x_mm + (it.width_mm - tw) / 2.0,
        };
        start < right && left < start + tw && it.y_mm < y + h && y < it.y_mm + it.height_mm
    })
}

/// Wedges from the top, clockwise, and a legend with each category's share.
fn pie(
    items: &mut Vec<Item>,
    values: &[(String, f64, String)],
    (field, kept, blank): (&str, Option<&[String]>, &str),
    side: LegendPosition,
    (x0, top, w, h): Area,
) {
    let positive: Vec<&(String, f64, String)> = values.iter().filter(|v| v.1 > 0.0).collect();
    let total: f64 = positive.iter().map(|v| v.1).sum();
    if total <= 0.0 {
        return;
    }
    let shares: Vec<String> =
        positive.iter().map(|(label, v, _)| format!("{}  {} %", named(label, blank), format::rounded(v / total * 100.0, 1))).collect();
    let texts: Vec<&str> = shares.iter().map(String::as_str).collect();
    // The pie's radius and centre, and its legend's entries: right of the pie by default.
    let (r, (cx, cy), placed) = match side {
        LegendPosition::Right => {
            let r = (h.min(w * 0.55) / 2.0 - 0.5).max(0.0);
            let legend_x = x0 + 2.0 * r + 4.5;
            (r, (x0 + r + 0.5, top + h / 2.0), column(&texts, (legend_x, top, x0 + w - legend_x, h)))
        }
        LegendPosition::Left => {
            let cw = column_width(&texts, w * 0.45);
            let left = x0 + cw + 4.0;
            let r = (h.min(x0 + w - left) / 2.0 - 0.5).max(0.0);
            (r, (left + r + 0.5, top + h / 2.0), column(&texts, (x0, top, cw, h)))
        }
        LegendPosition::Top | LegendPosition::Bottom => {
            let (placed, (rx, ry, rw, rh)) = place_legend(&texts, side, (x0, top, w, h));
            ((rh.min(rw) / 2.0 - 0.5).max(0.0), (rx + rw / 2.0, ry + rh / 2.0), placed)
        }
        LegendPosition::Hidden => ((h.min(w) / 2.0 - 0.5).max(0.0), (x0 + w / 2.0, top + h / 2.0), vec![None; texts.len()]),
    };
    if r <= 0.5 {
        return;
    }
    let mut angle = -std::f64::consts::FRAC_PI_2;
    for (i, ((label, v, _), share)) in positive.iter().zip(&shares).enumerate() {
        let first = items.len();
        let colour = shade(colour_of(i), kept.is_none_or(|k| k.iter().any(|v| v == label)));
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
        if let Some(Some(at)) = placed.get(i) {
            legend_entry(items, *at, &Entry { label: share.clone(), colour: colour.clone(), pick: None, line: false });
        }
        pick_from(items, first, field, label);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        NAME_PT, Names, TILT_DEG, TILT_PAD_MM, aligned_steps, data_steps, decimals, measure, name_lines, names_fit, names_height, shortened, steps,
        ticks, tilt_slot,
    };

    #[test]
    fn a_scatter_scale_spans_its_values_without_reaching_for_zero() {
        // 120..160: in steps of 10 from 120, where a bar's scale starts at zero.
        assert_eq!(data_steps(120.0, 160.0, 5), Some((120.0, 160.0, 10.0)));
        assert_eq!(steps(120.0, 160.0, 5).map(|s| s.0), Some(0.0));
        // Values all below zero stay below it.
        assert_eq!(data_steps(-30.0, -10.0, 4), Some((-30.0, -10.0, 5.0)));
        // A single value: a tenth of it either side (a tenth of 1 when it is smaller).
        assert_eq!(data_steps(5.0, 5.0, 4), Some((4.5, 5.5, 0.25)));
        assert_eq!(data_steps(200.0, 200.0, 4), Some((180.0, 220.0, 10.0)));
        assert_eq!(data_steps(0.0, f64::INFINITY, 4), None);
    }

    #[test]
    fn a_right_scale_takes_as_many_round_steps_as_the_left_one() {
        // 0..20 in 6 steps: 5 each, to 30 (2.5 would end at 15).
        assert_eq!(aligned_steps(0.0, 20.0, 6), Some((0.0, 30.0, 5.0)));
        // Either side of zero: from a whole number of steps below it.
        assert_eq!(aligned_steps(-3.0, 7.0, 5), Some((-5.0, 7.5, 2.5)));
        assert_eq!(aligned_steps(0.0, 0.0, 4), Some((0.0, 1.0, 0.25)));
        // One step can't hold values either side of zero; nothing to hold without steps or numbers.
        assert_eq!(aligned_steps(-1.0, 1.0, 1), None);
        assert_eq!(aligned_steps(0.0, 5.0, 0), None);
        assert_eq!(aligned_steps(0.0, f64::INFINITY, 3), None);
    }

    #[test]
    fn names_take_two_lines_are_tilted_or_thinned_out_to_fit_their_slots() {
        let wide = |t: &str| measure::width_mm(t, NAME_PT, false);
        let level = |every, lines| Names { every, first: 0, lines, tilt: None };
        // Names that fit stay on one line; else two, cut between words, when they fit whole.
        assert_eq!(names_fit(&["Lyon", "Paris"], 20.0), level(1, 1));
        assert_eq!(names_fit(&["Pressure washer", "Lyon"], 12.0), level(1, 2));
        assert_eq!(name_lines("Pressure washer", 11.0, 2), ["Pressure", "washer"]);
        // A word too long, or a name needing a third line, is shortened with "…" to its room
        // (names thinned out level on two lines).
        let long = name_lines("Supercalifragilisticexpialidocious crane", 11.0, 2);
        assert!(long[0].starts_with("Super") && long[0].ends_with('…') && long[1] == "crane", "{long:?}");
        let three = name_lines("Telescopic handler 14 m", 11.0, 2);
        assert!(three.len() == 2 && three[1].ends_with('…'), "{three:?}");
        assert!(long.iter().chain(&three).all(|l| wide(l) <= 11.0));
        assert_eq!(shortened("Lyon", 0.1), "…", "the ellipsis alone when nothing fits");
        assert_eq!(name_lines("", 10.0, 2), [""]);
        // Names that don't fit whole on two lines keep them in slots 10 mm wide, and are tilted
        // in narrower ones, each slot taking one when it is a tilted line's room across.
        let tilted = |every| Names { every, first: 0, lines: 1, tilt: Some(f64::INFINITY) };
        assert_eq!(names_fit(&["Supercalifragilisticexpialidocious crane", "Lyon"], 11.0), level(1, 2));
        assert_eq!(names_fit(&["Supercalifragilisticexpialidocious crane", "Lyon"], 8.0), tilted(1));
        assert!(tilt_slot() > measure::line_mm(NAME_PT) && tilt_slot() < 5.0, "{}", tilt_slot());
        // 31 dates in slots of 2.7 mm: tilted, every other (a slot is narrower than a line).
        let days: Vec<String> = (1..=31).map(|d| format!("2026-10-{d:02}")).collect();
        let days: Vec<&str> = days.iter().map(String::as_str).collect();
        assert_eq!(names_fit(&days, 2.7), tilted(2));
        // Short names fit as they are, however many: days of the month in 4 mm (2.75 mm each,
        // with the gap between names); in 2.7 mm, every other, level, as many as tilted.
        let numbers: Vec<String> = (1..=31).map(|d| d.to_string()).collect();
        let numbers: Vec<&str> = numbers.iter().map(String::as_str).collect();
        assert_eq!(names_fit(&numbers, 4.0), level(1, 1));
        assert_eq!(names_fit(&numbers, 2.7), level(2, 1));
        assert_eq!(names_fit(&[], 1.0), level(1, 1));
        // Tilted names take the room of the longest's box, up to 40 % of the chart, where the
        // longest is cut short.
        let mut fit = tilted(1);
        let (sin, cos) = TILT_DEG.to_radians().sin_cos();
        let h = names_height(&["Lyon", "Pressure washer"], &mut fit, 60.0);
        let longest = wide("Pressure washer") + TILT_PAD_MM;
        assert!((h - (0.5 + longest * sin + measure::line_mm(NAME_PT) * cos)).abs() < 1e-9, "{h}");
        assert_eq!(fit.tilt, Some(longest));
        let mut fit = tilted(1);
        assert!((names_height(&["Supercalifragilisticexpialidocious crane"], &mut fit, 30.0) - 12.0).abs() < 1e-9, "40 % of 30 mm");
        assert!(fit.tilt.is_some_and(|t| t < wide("Supercalifragilisticexpialidocious crane")));
    }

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
