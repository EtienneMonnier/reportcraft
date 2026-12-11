//! ReportCraft layout (L3): lays a report and its rows out as pages of positioned text,
//! toolkit-free. Writers (HTML here; PDF next, through craft-libs' craft-pdf) read `Document`.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod chart;
mod crosstab;
mod flow;
mod format;
mod formula;
mod html;
mod kpi;
pub mod measure;
pub mod pixels;
mod results;
mod slicer;
mod table;

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use reportcraft_core::image::Picture;
use reportcraft_core::{Cancel, Error, Result, RowSet, Value, limits};
use reportcraft_model::{AggregateFn, Band, ChartKind, Content, Element, ImageAnchor, ImageFit, Report, SubreportLink, TextStyle};
use serde::{Deserialize, Serialize};

pub use format::write as format_value;
pub use html::to_html;
pub use reportcraft_model::color_is_valid;
pub use table::{DataTable, TableCell, TableColumn, detail_table};

/// A laid-out report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub title: String,
    pub width_mm: f64,
    pub height_mm: f64,
    /// The page margin the layout used (items are already placed inside it).
    #[serde(default)]
    pub margin_mm: f64,
    pub pages: Vec<Page>,
    /// What the layout noticed and readers should know (a barcode too fine to print), once each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The report's language (`Report::locale`), for the words a writer adds itself (the name
    /// of a workbook's sheet of chart totals).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub locale: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Page {
    pub items: Vec<Item>,
}

/// One piece of text, positioned in millimetres from the page's top-left corner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub x_mm: f64,
    pub y_mm: f64,
    pub width_mm: f64,
    pub height_mm: f64,
    pub style: TextStyle,
    pub text: String,
    /// A line or rectangle over the item's box instead of text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    /// The number, boolean or date behind the text, with its format, for writers that keep
    /// values typed (a spreadsheet cell). `None` for fixed text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<Cell>,
    /// What clicking the item picks, for a viewer's filters: a chart's bar, wedge or category
    /// name, a cross-tab's line or column heading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<Pick>,
    /// The chart the item belongs to, for writers that make charts of their own (a
    /// spreadsheet's native charts).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<ChartPart>,
    /// Its text turned by this many degrees counter-clockwise, about the top corner of its box
    /// on the side it is aligned to (top-right for text aligned right, top-centre, top-left):
    /// a chart's names tilted under crowded slots. The box is the text's before it is turned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
}

impl Item {
    /// The point its text turns about, and the turn in radians counter-clockwise, less than a
    /// whole turn: `None` when it isn't turned (no angle, whole turns, or not a number).
    pub fn turn(&self) -> Option<((f64, f64), f64)> {
        let angle = self.angle.filter(|a| a.is_finite())?.rem_euclid(360.0);
        if angle == 0.0 {
            return None;
        }
        let x = match self.style.align {
            reportcraft_model::Align::Left => self.x_mm,
            reportcraft_model::Align::Center => self.x_mm + self.width_mm / 2.0,
            reportcraft_model::Align::Right => self.x_mm + self.width_mm,
        };
        Some(((x, self.y_mm), angle.to_radians()))
    }
}

/// An item's part in a chart. Writers that draw shapes draw the chart's items and skip its
/// frame; writers that make charts of their own (a spreadsheet) make one from the frame's totals
/// and leave the drawn items out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartPart {
    /// An item over the chart's whole box, with no text and no shape, holding its totals.
    Frame(Box<ChartData>),
    /// A bar, line, wedge, label or legend entry drawing the chart.
    Drawn,
}

/// A chart's totals as it draws them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartData {
    pub kind: ChartKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The category and value fields (the headings of a table of the totals).
    pub category: String,
    pub value: String,
    /// The field splitting each category's total into series, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_field: Option<String>,
    /// The categories drawn, in order: those with a total (in a pie, a total above zero).
    pub categories: Vec<String>,
    /// The series' names, in order (one named "" without a series field, and in a pie).
    pub series: Vec<String>,
    /// `totals[category][series]`: `None` where no row has both.
    pub totals: Vec<Vec<Option<f64>>>,
    /// Each series' colour (`#rrggbb`), as its legend entry shows it: faded when the viewer's
    /// filters leave the series out of a highlighted chart.
    pub series_colours: Vec<String>,
    /// `colours[category][series]`: the colour each total is drawn in, faded where the viewer's
    /// filters leave it out of a highlighted chart.
    pub colours: Vec<Vec<String>>,
    /// The totals' format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<reportcraft_model::Format>,
    /// Bars and lines: a value scale with gridlines; totals written over the bars or points;
    /// the series stacked in one bar per category.
    pub axis: bool,
    pub values: bool,
    pub stacked: bool,
    /// Stacked bars as shares of each category's total (100 %).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub percent: bool,
    /// Where the legend goes (`None`: the chart's default, above the series or right of a pie).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend: Option<reportcraft_model::LegendPosition>,
    /// Bars and lines: another value drawn as a line over them, on its own scale on the right.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<LineData>,
    /// Scatter: the value across (`totals` are up).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<ScatterX>,
}

/// A scatter's value across, as it draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScatterX {
    /// Its field: the scale's name, the heading of its totals.
    pub value: String,
    /// `totals[category][series]`, where the chart has a point (`None` elsewhere).
    pub totals: Vec<Vec<Option<f64>>>,
    /// Its totals' format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<reportcraft_model::Format>,
}

/// A chart's line on its own scale on the right, as it draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineData {
    /// Its field: its name in the legend, the heading of its totals.
    pub value: String,
    /// Its total for each category (`None` where it has none).
    pub totals: Vec<Option<f64>>,
    /// Its colour (`#rrggbb`), and each point's: faded where the viewer's filters leave the
    /// category out of a highlighted chart.
    pub colour: String,
    pub colours: Vec<String>,
    /// Its totals' format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<reportcraft_model::Format>,
}

/// The rows a click on an item stands for: those whose `field` reads `value`. A slicer shown as a
/// drop-down or a range offers its `choices` instead, which the designer opens on a click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub field: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Choices>,
}

/// What a drop-down or range slicer offers: the field's values over all the data, ascending
/// (dates by the day for a range).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    /// `true`: the rows between two of the values are kept (`Filter::range`); `false`: the values
    /// are ticked one by one (`Filter::values`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub range: bool,
    pub values: Vec<Choice>,
}

/// One value a slicer offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// What a filter keeps it by: a value of `Filter::values`, or a bound of its range.
    pub key: String,
    /// What it shows, in the slicer's format.
    pub text: String,
}

/// A viewer's filter: the rows whose `field` reads one of `values` (as `Value::to_string` writes
/// them, as `Pick::value` does), and lies within `range`. Either may be left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    pub field: String,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
}

/// The values a filter keeps between two bounds, both kept, either left open: a number is
/// compared as a number, a date by its day (`2026-03-31` keeps the whole of that day).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

impl Range {
    /// Whether `bound` can bound a range: a number or a date.
    pub fn reads(bound: &str) -> bool {
        number(bound).is_some() || day(bound).is_some()
    }

    /// Whether `v` lies within the range: a number between numbers, a text that reads as a date
    /// between dates (by the day), else a text that reads as a number between numbers. A blank
    /// value, or one a bound can't be compared with, is left out.
    pub fn keeps(&self, v: &Value) -> bool {
        let bounds = (self.from.as_deref(), self.to.as_deref());
        match v {
            Value::Int(_) | Value::Number(_) => v.as_f64().is_some_and(|n| within(n, bounds, number)),
            Value::Text(t) => match (day(t), number(t)) {
                (Some(d), _) => within(d, bounds, day),
                (None, Some(n)) => within(n, bounds, number),
                (None, None) => false,
            },
            Value::Null | Value::Bool(_) => false,
        }
    }
}

/// `text` as a finite number.
fn number(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

/// The day of `text` read as a date.
pub(crate) fn day(text: &str) -> Option<chrono::NaiveDate> {
    format::parse_date(text).map(|d| d.date())
}

/// Whether `v` lies between the bounds that are set, each read by `read`: a bound that doesn't
/// read leaves nothing within.
fn within<T: PartialOrd>(v: T, (from, to): (Option<&str>, Option<&str>), read: fn(&str) -> Option<T>) -> bool {
    let holds = |bound: Option<&str>, ok: fn(&T, &T) -> bool| bound.is_none_or(|b| read(b).is_some_and(|b| ok(&v, &b)));
    holds(from, T::ge) && holds(to, T::le)
}

/// The rows of `rows` every filter keeps; filters on fields `rows` doesn't have are ignored.
/// `None` when no filter applies (all the rows are kept). A blank filter value ("") keeps the
/// rows whose field is blank (`key`).
pub fn filtered(rows: &RowSet, filters: &[Filter]) -> Option<RowSet> {
    let active: Vec<(usize, &Filter)> = filters.iter().filter_map(|f| rows.column_index(&f.field).map(|c| (c, f))).collect();
    if active.is_empty() {
        return None;
    }
    let wanted = |f: &Filter, v: &Value| {
        let k = key(v);
        (f.values.is_empty() || f.values.iter().any(|w| if w.trim().is_empty() { k.is_empty() } else { *w == k }))
            && f.range.as_ref().is_none_or(|r| r.keeps(v))
    };
    let keep = |row: &Vec<Value>| active.iter().all(|(c, f)| row.get(*c).is_some_and(|v| wanted(f, v)));
    Some(RowSet { columns: rows.columns.clone(), rows: rows.rows.iter().filter(|r| keep(r)).cloned().collect() })
}

/// The key a value is grouped, picked and filtered by: its text (`Value::to_string`), "" for a
/// blank value (null, or text of spaces only).
pub(crate) fn key(v: &Value) -> String {
    let text = v.to_string();
    if text.trim().is_empty() { String::new() } else { text }
}

/// What a key is called where it names something (a chart's category or series, a cross-tab's
/// heading, a slicer's line): itself, or `blank` (the locale's word) for a blank one.
pub(crate) fn named<'a>(key: &'a str, blank: &'a str) -> &'a str {
    if key.trim().is_empty() { blank } else { key }
}

/// A typed value and the format its text was written with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub value: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<reportcraft_model::Format>,
}

/// A drawn shape. Colours are validated `#rgb`/`#rrggbb` strings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Shape {
    /// From the box's top-left corner to its bottom-right corner.
    Line {
        thickness_mm: f64,
        color: String,
    },
    Rect {
        border_mm: f64,
        border_color: String,
        fill: Option<String>,
    },
    /// A barcode drawn over the box: `rows` × `columns` modules, row-major, `1` dark and `0`
    /// light, to be surrounded by `quiet` light modules. A linear barcode has one row, stretched
    /// to the box's height; a matrix code is square, as large as the box allows.
    Barcode {
        columns: usize,
        rows: usize,
        quiet: usize,
        modules: String,
    },
    /// A filled polygon (a pie chart's wedge): its corners in millimetres from the page's corner;
    /// the item's box bounds them.
    Polygon {
        points: Vec<[f64; 2]>,
        fill: String,
    },
    /// A PNG or JPEG picture stretched over the box (the layout has already fitted the box to
    /// the picture's proportions when they are kept).
    Image {
        format: reportcraft_core::image::ImageFormat,
        width_px: u32,
        height_px: u32,
        data: reportcraft_core::image::ImageData,
    },
}

/// The render value holding when the data was read (RFC 3339), for `Content::RefreshedAt`.
pub const REFRESHED_AT: &str = "@refreshed_at";
/// The render value holding when the report was rendered (RFC 3339), for `Content::PrintedAt`.
pub const PRINTED_AT: &str = "@printed_at";
/// The render value holding how many label positions of the first page are already used (a
/// partly used sheet): the first label goes into the next one.
pub const SKIP_LABELS: &str = "@skip_labels";

/// Height of the text under a linear barcode.
const BARCODE_TEXT_MM: f64 = reportcraft_barcode::TEXT_MM;
/// The narrowest bar or square (millimetres) an ordinary printer renders and a scanner reads
/// reliably; finer ones get a warning.
pub const MIN_BARCODE_MODULE_MM: f64 = reportcraft_barcode::MIN_MODULE_MM;

/// Rows laid out between two looks at the cancel flag.
const CANCEL_EVERY: usize = 256;

/// Parameter values for one render, by parameter name.
pub type Params = BTreeMap<String, String>;

/// Named datasets that subreports read.
pub type Datasets = BTreeMap<String, Arc<RowSet>>;

/// Lays `report` out over `rows`.
pub fn layout(report: &Report, rows: &RowSet, params: &Params) -> Result<Document> {
    layout_with_cancel(report, rows, params, &Cancel::default())
}

/// `layout`, stopping with an error once `cancel` is raised or past its deadline.
pub fn layout_with_cancel(report: &Report, rows: &RowSet, params: &Params, cancel: &Cancel) -> Result<Document> {
    render(report, rows, &Datasets::new(), params, cancel)
}

/// Reads the picture files that image fields name by a relative path (Odoo's `store_fname`, a
/// file in a folder of photos): the layout reads no file itself, the caller decides where they
/// may come from. `None` when there is no such picture.
pub trait PictureFiles: Sync {
    fn read(&self, path: &str) -> Option<Picture>;
}

/// No picture files: image fields show base64 text and `data:` URIs only.
pub struct NoPictureFiles;

impl PictureFiles for NoPictureFiles {
    fn read(&self, _: &str) -> Option<Picture> {
        None
    }
}

/// `layout_with_cancel`, with the datasets the report's subreports read.
pub fn render(report: &Report, rows: &RowSet, datasets: &Datasets, params: &Params, cancel: &Cancel) -> Result<Document> {
    render_with_files(report, rows, datasets, params, cancel, &NoPictureFiles)
}

/// `render`, with picture files for image fields that name one.
pub fn render_with_files(
    report: &Report,
    rows: &RowSet,
    datasets: &Datasets,
    params: &Params,
    cancel: &Cancel,
    files: &dyn PictureFiles,
) -> Result<Document> {
    render_view(report, rows, datasets, params, cancel, files, &[])
}

/// `render_with_files`, showing only the rows `filters` keep: totals, groups, charts and KPI
/// tiles over them, slicers over all the rows with the kept values ticked. Filters apply after
/// named formulas and subreport results are computed, so they may name those too.
pub fn render_view(
    report: &Report,
    rows: &RowSet,
    datasets: &Datasets,
    params: &Params,
    cancel: &Cancel,
    files: &dyn PictureFiles,
    filters: &[Filter],
) -> Result<Document> {
    report.validate()?;
    let computed = results::prepared(report, rows, datasets, params, cancel)?;
    let all = computed.as_ref().unwrap_or(rows);
    let kept = filtered(all, filters);
    let ctx = Context { datasets, params, cancel, files, depth: 0, filters, all: Some(all) };
    let rows = kept.as_ref().unwrap_or(all);
    if report.page.fit_to_content {
        return fitted_page(report, rows, &ctx);
    }
    Ok(run_paged(report, rows, &ctx)?.into_document())
}

/// Tallest page a page fitted to its content grows to: the largest page `Report::validate` allows.
const FITTED_PAGE_MAX_MM: f64 = reportcraft_model::MAX_PAGE_MM;

/// Lays out a report whose page fits its content (a dashboard): one page as wide as its elements
/// with the margins around them, without page breaks, as tall as its bands with the page footer
/// right below the last one. Content taller than 5 m is cut into pages of 5 m, with a warning.
fn fitted_page(report: &Report, rows: &RowSet, ctx: &Context<'_>) -> Result<Document> {
    let width_mm = report.fitted_width_mm();
    let page = reportcraft_model::PageSetup {
        paper: None,
        orientation: reportcraft_model::Orientation::Portrait,
        width_mm,
        height_mm: FITTED_PAGE_MAX_MM,
        ..report.page
    };
    let groups = report.groups.iter().map(|g| reportcraft_model::Group { page_break_before: false, ..g.clone() }).collect();
    let mut tall = Report { page, groups, ..report.clone() };
    for (name, _) in report.bands() {
        if let Some(band) = tall.band_mut(&name) {
            band.page_break_before_if = None;
            band.page_break_after_if = None;
            band.rows_per_page = None;
        }
    }
    // Measured without the page footer, which then goes right below the content.
    let bare = Report { page_footer: Band::default(), ..tall.clone() };
    let measured = run(&bare, rows, ctx, Some(vec![1]))?;
    if measured.pages.len() > 1 {
        let mut w = run_paged(&tall, rows, ctx)?;
        w.warnings.push(format!("The content is taller than {} m: it is cut into pages of that height.", FITTED_PAGE_MAX_MM / 1000.0));
        return Ok(w.into_document());
    }
    let height_mm = measured.content_bottom + tall.page_footer.height_mm + tall.page.margin_mm;
    let short = Report { page: reportcraft_model::PageSetup { height_mm, ..tall.page }, ..tall };
    if short.page_footer.is_empty() {
        let mut doc = measured.into_document();
        doc.height_mm = height_mm;
        return Ok(doc);
    }
    Ok(run(&short, rows, ctx, Some(vec![1]))?.into_document())
}

/// Lays the report out; again, with the page counts the first layout found, when a formula
/// shows `TOTALPAGES()` (until they no longer change, at most three times in all).
fn run_paged<'a>(report: &'a Report, rows: &'a RowSet, ctx: &Context<'a>) -> Result<Writer<'a>> {
    let mut w = run(report, rows, ctx, None)?;
    if !uses_total_pages(report) {
        return Ok(w);
    }
    for _ in 0..2 {
        let totals = w.run_totals();
        let again = run(report, rows, ctx, Some(totals.clone()))?;
        let settled = again.run_totals() == totals;
        w = again;
        if settled {
            break;
        }
    }
    Ok(w)
}

/// A formula's result as a finite number: a number, or text that reads as one (a parameter
/// passed without being declared); `None` for anything else.
fn number_of(v: &reportcraft_expr::Val) -> Option<f64> {
    match v {
        reportcraft_expr::Val::Number(n) => Some(*n),
        reportcraft_expr::Val::Text(t) => t.trim().parse().ok(),
        _ => None,
    }
    .filter(|n: &f64| n.is_finite())
}

/// Whether a formula of the report's bands (elements and conditions) shows `TOTALPAGES()`.
fn uses_total_pages(report: &Report) -> bool {
    let uses = |f: &String| reportcraft_expr::parse(f).is_ok_and(|e| e.uses_total_pages());
    report.bands().into_iter().any(|(_, band)| {
        [&band.visible_if, &band.page_break_before_if, &band.page_break_after_if].into_iter().flatten().any(uses)
            || band.elements.iter().any(|el| {
                matches!(&el.content, Content::Formula { expression } if uses(expression))
                    || [&el.visible_if, &el.color_formula, &el.background_formula, &el.bold_if].into_iter().flatten().any(uses)
            })
    })
}

/// `render`, on one endless page as wide as the report's body, for writers that don't paginate
/// (a spreadsheet): the page header once at the top, no page footer, one column, no page breaks.
/// Items are placed from the page's corner (no margin).
pub fn render_continuous(report: &Report, rows: &RowSet, datasets: &Datasets, params: &Params, cancel: &Cancel) -> Result<Document> {
    render_continuous_with_files(report, rows, datasets, params, cancel, &NoPictureFiles)
}

/// `render_continuous`, with picture files for image fields that name one.
pub fn render_continuous_with_files(
    report: &Report,
    rows: &RowSet,
    datasets: &Datasets,
    params: &Params,
    cancel: &Cancel,
    files: &dyn PictureFiles,
) -> Result<Document> {
    render_continuous_view(report, rows, datasets, params, cancel, files, &[])
}

/// `render_continuous_with_files`, showing only the rows `filters` keep (as `render_view`).
pub fn render_continuous_view(
    report: &Report,
    rows: &RowSet,
    datasets: &Datasets,
    params: &Params,
    cancel: &Cancel,
    files: &dyn PictureFiles,
    filters: &[Filter],
) -> Result<Document> {
    report.validate()?;
    let page = reportcraft_model::PageSetup {
        paper: None,
        orientation: reportcraft_model::Orientation::Portrait,
        width_mm: report.page.body_width(),
        height_mm: SUBREPORT_PAGE_MM,
        margin_mm: 0.0,
        columns: 1,
        column_gap_mm: 0.0,
        column_order: reportcraft_model::ColumnOrder::Down,
        fit_to_content: false,
    };
    let groups = report
        .groups
        .iter()
        .map(|g| reportcraft_model::Group { keep_together: false, page_break_before: false, repeat_header: false, min_rows: None, ..g.clone() })
        .collect();
    let endless = Report { page, groups, page_footer: Band::default(), ..report.clone() };
    // A sheet has no label positions to skip.
    let mut params = params.clone();
    params.remove(SKIP_LABELS);
    let params = &params;
    let computed = results::prepared(&endless, rows, datasets, params, cancel)?;
    let all = computed.as_ref().unwrap_or(rows);
    let kept = filtered(all, filters);
    let ctx = Context { datasets, params, cancel, files, depth: 0, filters, all: Some(all) };
    // One page: page 1 of 1.
    let mut doc = run(&endless, kept.as_ref().unwrap_or(all), &ctx, Some(vec![1]))?.into_document();
    // Nothing goes below the last item.
    doc.height_mm = doc.pages.iter().flat_map(|p| &p.items).map(|i| i.y_mm + i.height_mm).fold(0.0, f64::max);
    Ok(doc)
}

/// The pages `spec` names, in document order: `1-3,5`, `8-` (to the end), `-2` (from the start),
/// spaces allowed. Page numbers start at 1; pages past the end are ignored, a page named twice is
/// kept once. An empty selection or a malformed range is an error.
pub fn select_pages(doc: &Document, spec: &str) -> Result<Document> {
    let count = doc.pages.len();
    let bad = |part: &str| Error::Invalid(format!("pages: `{part}` is not a page or a range like 2-5"));
    let mut keep = vec![false; count];
    for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let number = |t: &str| t.trim().parse::<usize>().ok().filter(|n| *n >= 1).ok_or_else(|| bad(part));
        let (from, to) = match part.split_once('-') {
            Some((a, b)) => {
                let from = if a.trim().is_empty() { 1 } else { number(a)? };
                // An open end runs to the last page, or names none when it starts past it.
                (from, if b.trim().is_empty() { count.max(from) } else { number(b)? })
            }
            None => (number(part)?, number(part)?),
        };
        if from > to {
            return Err(Error::Invalid(format!("pages: `{part}` ends before it starts")));
        }
        for page in from..=to.min(count) {
            if let Some(k) = keep.get_mut(page - 1) {
                *k = true;
            }
        }
    }
    let pages: Vec<Page> = doc.pages.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| p.clone()).collect();
    if pages.is_empty() {
        return Err(Error::Invalid(format!("pages: `{spec}` names none of the {count} page(s)")));
    }
    Ok(Document { pages, ..doc.clone() })
}

/// The values of `expression` for the first `limit` rows of `rows` (in data order), with the
/// report's subreport results (from `datasets`) and named formulas computed and every row
/// summarised: what a formula shows before it is placed in a band.
pub fn evaluate_formula(
    report: &Report,
    (rows, datasets): (&RowSet, &Datasets),
    params: &Params,
    expression: &str,
    limit: usize,
) -> Result<Vec<Value>> {
    let expr = reportcraft_expr::parse(expression).map_err(|e| Error::Invalid(format!("formula: {e}")))?;
    let computed = results::prepared(report, rows, datasets, params, &Cancel::default())?;
    let rows = computed.as_ref().unwrap_or(rows);
    let all: Vec<usize> = (0..rows.rows.len()).collect();
    let memo = formula::Memo::default();
    let now = formula::now(params);
    let at = |current: Option<usize>| {
        let env = formula::BandEnv {
            report,
            rows,
            current,
            summary: &all,
            order: &all,
            pages: (None, None),
            params,
            now,
            memo: &memo,
            locale: formula::locale_of(report),
        };
        formula::to_value(reportcraft_expr::evaluate(&expr, &env))
    };
    if all.is_empty() {
        return Ok(vec![at(None)]);
    }
    Ok(all.iter().take(limit).map(|&r| at(Some(r))).collect())
}

/// What a report and its subreports share while being laid out.
#[derive(Clone, Copy)]
struct Context<'a> {
    datasets: &'a Datasets,
    params: &'a Params,
    cancel: &'a Cancel,
    files: &'a dyn PictureFiles,
    /// 0 for the main report, 1 for its subreports…
    depth: usize,
    /// The viewer's filters, and the rows before them (what slicers list); none in subreports.
    filters: &'a [Filter],
    all: Option<&'a RowSet>,
}

/// Lays a (validated) report out and hands back the writer with every page; `page_totals` are
/// each page's page count from an earlier layout, for `TOTALPAGES()`.
fn run<'a>(report: &'a Report, rows: &'a RowSet, ctx: &Context<'a>, page_totals: Option<Vec<usize>>) -> Result<Writer<'a>> {
    let cancel = ctx.cancel;
    let group_cols = report
        .groups
        .iter()
        .map(|g| rows.column_index(&g.field).ok_or_else(|| Error::NotFound(format!("group field `{}`", g.field))))
        .collect::<Result<Vec<_>>>()?;
    let order = sorted_rows(report, rows, &group_cols)?;
    let mut w = Writer::new(report, rows, ctx);
    w.order.clone_from(&order);
    w.page_totals = page_totals;
    w.next_row = order.first().copied();
    // Page one: the report header comes first, then the page header.
    w.start_page(false, &order)?;
    w.whole_report = true;
    w.full_band(&report.report_header, Scope::new(&order, order.first().copied()), &order)?;
    w.whole_report = false;
    w.header_marks = w.marks.len();
    w.page_header();
    if ctx.depth == 0 {
        w.skip_labels(ctx.params.get(SKIP_LABELS).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0))?;
    }
    let mut open_from = 0;
    for (pos, &row) in order.iter().enumerate() {
        if pos % CANCEL_EVERY == 0 {
            cancel.check("the render")?;
        }
        if pos > 0 {
            let prev = order.get(pos - 1).copied().unwrap_or(row);
            let level = group_cols.iter().position(|&c| rows.value(row_of(rows, prev), c) != rows.value(row_of(rows, row), c));
            if let Some(level) = level {
                w.close_groups(&order, pos, level)?;
                open_from = level;
            } else {
                open_from = group_cols.len();
            }
        }
        // Group footers closed above belong to the rows before; a page started from here on
        // starts with this row.
        w.next_row = Some(row);
        // Where each group opening here ends, and what was placed before their headers.
        let ends: Vec<usize> = (open_from..group_cols.len()).map(|level| group_end(rows, &order, pos, level, &group_cols)).collect();
        let placed = w.marks.len();
        for (level, &end) in (open_from..group_cols.len()).zip(&ends) {
            let Some(group) = report.groups.get(level) else { continue };
            if (group.page_break_before || w.rows_full()) && !w.fresh {
                w.new_page(&order)?;
            } else if group.keep_together && !w.fresh {
                let height = w.group_height(&order, (pos, end), level, &group_cols);
                if height > w.body_bottom() - w.y && height <= w.body_bottom() - w.top_after_headers() {
                    w.new_page(&order)?;
                }
            }
            if group.restart_page_numbers && w.restarts.last() != Some(&w.pages.len()) {
                w.restarts.push(w.pages.len());
            }
            w.open.push(OpenGroup { level, start: pos, end });
            if let Some(scope) = order.get(pos..end) {
                let kept = starting_rows(report, open_from, &ends, pos, level);
                let innermost = (pos, ends.last().copied().unwrap_or(end));
                let (height, _) = w.rows_height(&order, &group_cols, (pos, kept), innermost);
                let following = header_following(report, level, &w, height);
                w.band_in_keeping(&group.header, Scope::new(scope, Some(row)), &order, following)?;
            }
        }
        let group = w.open.last().copied().and_then(|g| order.get(g.start..g.end)).unwrap_or(&order);
        let scope = Scope { group: Some(group), ..Scope::new(std::slice::from_ref(&row), Some(row)) };
        // A group's first rows stay together when no header took them along.
        let first = if w.marks.len() == placed { starting_rows(report, open_from, &ends, pos, open_from) } else { 0 };
        let kept = first.max(ending_rows(report, &w.open, pos)).max(1);
        let innermost = w.open.last().map_or((0, order.len()), |g| (g.start, g.end));
        // A row kept alone needs no measuring: what follows it is all that is asked for.
        let heights =
            if kept > 1 { w.rows_height(&order, &group_cols, (pos, kept), innermost) } else { (report.detail.height_mm, report.detail.height_mm) };
        let following = detail_following(report, &w, (kept, heights), |p| closing_after(report, rows, &order, pos + p, &group_cols));
        w.detail(&report.detail, scope, &order, following)?;
    }
    if !order.is_empty() {
        if report.groups.is_empty() {
            w.fill_rows();
        }
        w.close_groups(&order, order.len(), 0)?;
    }
    w.whole_report = true;
    w.full_band(&report.report_footer, Scope::new(&order, order.last().copied()), &order)?;
    w.whole_report = false;
    w.finish_page()?;
    Ok(w)
}

/// Height of the endless page a subreport is laid out on before it is cut into blocks.
const SUBREPORT_PAGE_MM: f64 = 1e9;

/// A stretch of laid-out content that moves as one: a band, or part of a subreport. Its items
/// run from `item` to the next block's `item`.
#[derive(Debug, Clone, Copy)]
struct Mark {
    item: usize,
    top: f64,
    height: f64,
    /// Never left alone at the bottom of a page: it moves on with the next block when that
    /// doesn't fit after it (a band kept with the next one).
    keep: bool,
}

/// A subreport's content cut at its band boundaries, items relative to each block's top.
#[derive(Clone)]
struct Block {
    height: f64,
    items: Vec<Item>,
    keep: bool,
}

/// Lays a subreport out over its rows on an endless page as wide as its element, and cuts it
/// into the blocks the parent places one after another.
/// Also says how many of the first blocks are its report header.
fn subreport_blocks(child: &Report, rows: &RowSet, ctx: &Context<'_>) -> Result<(Vec<Block>, usize, Vec<String>)> {
    let computed = results::prepared(child, rows, ctx.datasets, ctx.params, ctx.cancel)?;
    let w = run(child, computed.as_ref().unwrap_or(rows), ctx, None)?;
    let warnings = w.warnings;
    let heads = w.header_marks;
    let mut items: Vec<Item> = w.pages.into_iter().flat_map(|p| p.items).collect();
    let marks = w.marks;
    let mut blocks = Vec::with_capacity(marks.len());
    for m in marks.iter().rev() {
        let mut part = items.split_off(m.item.min(items.len()));
        for it in &mut part {
            it.y_mm -= m.top;
        }
        blocks.push(Block { height: m.height, items: part, keep: m.keep });
    }
    blocks.reverse();
    Ok((blocks, heads, warnings))
}

/// The report a subreport element lays out: its own bands on an endless page as wide as the
/// element, without page header or footer.
fn subreport_report(child: &Report, width_mm: f64) -> Report {
    let page = reportcraft_model::PageSetup {
        paper: None,
        orientation: reportcraft_model::Orientation::Portrait,
        width_mm,
        height_mm: SUBREPORT_PAGE_MM,
        margin_mm: 0.0,
        columns: 1,
        column_gap_mm: 0.0,
        column_order: reportcraft_model::ColumnOrder::Down,
        fit_to_content: false,
    };
    Report { page, page_header: Band::default(), page_footer: Band::default(), ..child.clone() }
}

/// The text a value matches on in a subreport link: `1`, `1.0` and `"1"` match.
fn link_key(v: &Value) -> String {
    v.to_string()
}

/// Where a `px_w` × `px_h` picture goes in a `w` × `h` box: offset and size, in millimetres.
/// With `Cover` the picture is larger than the box on one side (a negative offset): what lies
/// outside the box is cut off (`cover_crop`).
pub fn fitted(fit: ImageFit, anchor: Option<ImageAnchor>, w: f64, h: f64, px_w: u32, px_h: u32) -> (f64, f64, f64, f64) {
    let ratio = f64::from(px_w) / f64::from(px_h.max(1));
    if fit == ImageFit::Stretch || w <= 0.0 || h <= 0.0 || !ratio.is_finite() || ratio <= 0.0 {
        return (0.0, 0.0, w, h);
    }
    // The picture is fitted to the box's height when it is the wider of the two (contain), or
    // the narrower (cover).
    let by_height = (w / h > ratio) == (fit == ImageFit::Contain);
    let share = match anchor.unwrap_or_default() {
        ImageAnchor::Start => 0.0,
        ImageAnchor::Center => 0.5,
        ImageAnchor::End => 1.0,
    };
    if by_height {
        let width = h * ratio;
        ((w - width) * share, 0.0, width, h)
    } else {
        let height = w / ratio;
        (0.0, (h - height) * share, w, height)
    }
}

/// The part of a `px_w` × `px_h` picture a `w` × `h` box shows when it covers the box: `(x, y,
/// width, height)` in pixels, at least one pixel a side.
pub fn cover_crop(anchor: Option<ImageAnchor>, w: f64, h: f64, px_w: u32, px_h: u32) -> (u32, u32, u32, u32) {
    let (dx, dy, pw, ph) = fitted(ImageFit::Cover, anchor, w, h, px_w, px_h);
    let part = |offset: f64, size: f64, total: f64, px: u32| {
        if total <= 0.0 || !total.is_finite() {
            return (0, px);
        }
        let len = ((size / total * f64::from(px)).round() as u32).clamp(1, px.max(1));
        let start = ((-offset / total * f64::from(px)).round().max(0.0) as u32).min(px.saturating_sub(len));
        (start, len)
    };
    let (x, cw) = part(dx, w, pw, px_w);
    let (y, ch) = part(dy, h, ph, px_h);
    (x, y, cw, ch)
}

/// The part of `p` a `width_mm` × `height_mm` box shows when it covers it, as a PNG sampled down
/// to print resolution; `p` itself when it fits already, `None` when it can't be decoded.
fn covered(p: Picture, anchor: Option<ImageAnchor>, width_mm: f64, height_mm: f64) -> Option<Picture> {
    let rect = cover_crop(anchor, width_mm, height_mm, p.width_px, p.height_px);
    if rect == (0, 0, p.width_px, p.height_px) {
        return Some(p);
    }
    let part = pixels::crop(&pixels::decode(&p)?, rect)?;
    let part = pixels::reduce(&part, pixels::print_pixels(width_mm, height_mm)).unwrap_or(part);
    let png = pixels::encode_png(&part)?;
    Some(Picture {
        format: reportcraft_core::image::ImageFormat::Png,
        width_px: part.width,
        height_px: part.height,
        data: reportcraft_core::image::ImageData(png.into()),
    })
}

pub(crate) fn row_of(rows: &RowSet, i: usize) -> &[reportcraft_core::Value] {
    rows.rows.get(i).map_or(&[], Vec::as_slice)
}

/// Row indices sorted by the group fields, then the report's sort keys (stable).
fn sorted_rows(report: &Report, rows: &RowSet, group_cols: &[usize]) -> Result<Vec<usize>> {
    let mut keys: Vec<(usize, bool)> = group_cols.iter().map(|&c| (c, false)).collect();
    for s in &report.sort {
        let c = rows.column_index(&s.field).ok_or_else(|| Error::NotFound(format!("sort field `{}`", s.field)))?;
        keys.push((c, s.descending));
    }
    let mut order: Vec<usize> = (0..rows.rows.len().min(limits::MAX_ROWS)).collect();
    order.sort_by(|&a, &b| {
        keys.iter()
            .map(|&(c, desc)| {
                let o = rows.value(row_of(rows, a), c).sort_cmp(rows.value(row_of(rows, b), c));
                if desc { o.reverse() } else { o }
            })
            .find(|o| *o != Ordering::Equal)
            .unwrap_or(Ordering::Equal)
    });
    Ok(order)
}

/// The height of what closes after the row at `pos`: the footers of the groups that end with it
/// and, after the last row, the report footer (what a detail row kept with the next band keeps).
fn closing_after(report: &Report, rows: &RowSet, order: &[usize], pos: usize, group_cols: &[usize]) -> f64 {
    let Some(&row) = order.get(pos) else { return 0.0 };
    let (from, end) = match order.get(pos + 1) {
        None => (0, report.report_footer.height_mm),
        Some(&next) => {
            let changed = group_cols.iter().position(|&c| rows.value(row_of(rows, row), c) != rows.value(row_of(rows, next), c));
            (changed.unwrap_or(group_cols.len()), 0.0)
        }
    };
    report.groups.iter().skip(from).map(|g| g.footer.height_mm).sum::<f64>() + end
}

/// How many detail rows must stay with the header of the group at `level` opening at `pos`
/// (orphan control): the most it or a group inside it asks for (`min_rows`), never more than the
/// group holds. `ends` are where the groups from `from` down end.
fn starting_rows(report: &Report, from: usize, ends: &[usize], pos: usize, level: usize) -> usize {
    (from..)
        .zip(ends)
        .skip(level.saturating_sub(from))
        .filter_map(|(l, &end)| {
            let n = report.groups.get(l)?.min_rows?;
            Some(usize::try_from(n).unwrap_or(usize::MAX).min(end.saturating_sub(pos)))
        })
        .max()
        .unwrap_or(0)
}

/// How many detail rows, the one at `pos` first, must stay together because they end an open
/// group that asks for `min_rows` (widow control). Only when as many rows come before them in
/// the group: moving them on must not leave its start short.
fn ending_rows(report: &Report, open: &[OpenGroup], pos: usize) -> usize {
    open.iter()
        .filter_map(|g| {
            let n = usize::try_from(report.groups.get(g.level)?.min_rows?).ok()?;
            (n > 1 && g.end.checked_sub(pos) == Some(n) && pos.saturating_sub(g.start) >= n).then_some(n)
        })
        .max()
        .unwrap_or(0)
}

/// What must fit below the header of the group at `level` for it to stay where it is: the inner
/// groups' headers and the detail rows kept with it (`rows`, their height; one row when the
/// header is kept with the next band). A request no page could hold falls back to the latter.
fn header_following(report: &Report, level: usize, w: &Writer<'_>, rows: f64) -> f64 {
    let Some(group) = report.groups.get(level) else { return 0.0 };
    let inner = report.groups.iter().skip(level + 1).map(|g| g.header.height_mm).sum::<f64>();
    let kept = if group.header.keep_with_next { inner + report.detail.height_mm } else { 0.0 };
    if rows <= 0.0 {
        return kept;
    }
    let following = inner + rows;
    if group.header.height_mm + following > w.body_bottom() - w.top_after_headers() + EPSILON { kept } else { following.max(kept) }
}

/// What must fit below a detail row for it to stay where it is: the rest of the `kept` rows
/// kept together with it (`height` for all of them, `own` for the row itself) and, with
/// `keep_with_next`, what closes after the last of them (`closing(n)`: after the row `n` places
/// on). A run no page could hold falls back to what `keep_with_next` asks for the row alone.
fn detail_following(report: &Report, w: &Writer<'_>, (kept, (height, own)): (usize, (f64, f64)), closing: impl Fn(usize) -> f64) -> f64 {
    let kwn = report.detail.keep_with_next;
    let following = (height - own).max(0.0) + if kwn { closing(kept.saturating_sub(1)) } else { 0.0 };
    if kept > 1 && own + following > w.body_bottom() - w.top_after_headers() + EPSILON {
        return if kwn { closing(0) } else { 0.0 };
    }
    following
}

/// The first position of the group at `level` that holds position `p`.
fn group_start(rows: &RowSet, order: &[usize], p: usize, level: usize, group_cols: &[usize]) -> usize {
    let at = order.get(p).map_or(&[][..], |&r| row_of(rows, r));
    let same = |r: usize| group_cols.iter().take(level + 1).all(|&c| rows.value(row_of(rows, r), c) == rows.value(at, c));
    order.get(..p).map_or(p, |before| before.iter().rposition(|&r| !same(r)).map_or(0, |n| n + 1))
}

/// One past the last position of the group at `level` that starts at `start`.
fn group_end(rows: &RowSet, order: &[usize], start: usize, level: usize, group_cols: &[usize]) -> usize {
    let first = order.get(start).map_or(&[][..], |&r| row_of(rows, r));
    let same = |r: usize| group_cols.iter().take(level + 1).all(|&c| rows.value(row_of(rows, r), c) == rows.value(first, c));
    order.iter().skip(start).position(|&r| !same(r)).map_or(order.len(), |n| start + n)
}

/// The most lines a text that can grow takes (the last holds the rest).
const MAX_GROWN_LINES: usize = 500;
/// Two positions this close (millimetres) are the same.
const EPSILON: f64 = 1e-6;

/// Text an element writes (its value can wrap, or be blank).
fn is_text(content: &Content) -> bool {
    matches!(content, Content::Text { .. } | Content::Field { .. } | Content::Formula { .. })
}

/// An element of a band, for one row: where it is drawn, the height its text takes, and whether
/// it holds on to its room (drawn, and not blank in a band that can shrink).
struct Span {
    y: f64,
    h: f64,
    grown: f64,
    kept: bool,
}

/// A band placed for one row: each element's top and height, and its left edge and width, when
/// they differ from the band's.
struct Fit {
    at: Option<Vec<(f64, f64)>>,
    across: Option<Vec<(f64, f64)>>,
    height: f64,
}

impl Fit {
    fn plain(band: &Band) -> Self {
        Self { at: None, across: None, height: band.height_mm }
    }

    /// The band cut into strips at its elements' edges: a strip only elements that let go of
    /// their room cover closes up (in a band that can shrink), and below an element that grew
    /// every element moves down by its growth (the largest, when several end on the same line).
    fn of(band: &Band, spans: &[Span]) -> Self {
        let mut edges: Vec<f64> = spans.iter().flat_map(|s| [s.y, s.y + s.h]).chain([0.0, band.height_mm]).collect();
        edges.sort_by(f64::total_cmp);
        edges.dedup_by(|a, b| (*a - *b).abs() < EPSILON);
        let covers = |s: &Span, a: f64, b: f64| s.h > 0.0 && s.y <= a + EPSILON && s.y + s.h >= b - EPSILON;
        // (edge, room it adds below it): growth at an element's bottom, closed strips taken off.
        let mut moves: Vec<(f64, f64)> = Vec::new();
        for pair in edges.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if band.can_shrink && spans.iter().any(|s| covers(s, a, b)) && !spans.iter().any(|s| s.kept && covers(s, a, b)) {
                moves.push((b, a - b));
            }
        }
        for &e in &edges {
            let growth = spans.iter().filter(|s| s.kept && (s.y + s.h - e).abs() < EPSILON).map(|s| s.grown - s.h).fold(0.0, f64::max);
            if growth > EPSILON {
                moves.push((e, growth));
            }
        }
        if moves.is_empty() {
            return Self::plain(band);
        }
        let shift = |y: f64| moves.iter().filter(|(e, _)| *e <= y + EPSILON).map(|(_, d)| d).sum::<f64>();
        let at: Vec<(f64, f64)> = spans.iter().map(|s| (s.y + shift(s.y), if s.kept { s.grown } else { s.h })).collect();
        let bottom = spans.iter().zip(&at).filter(|(s, _)| s.kept).map(|(_, (y, h))| y + h).fold(0.0, f64::max);
        let height = (band.height_mm + shift(band.height_mm)).max(bottom).max(0.0);
        Self { at: Some(at), across: None, height }
    }

    fn y(&self, i: usize, el: &Element) -> f64 {
        self.at.as_ref().and_then(|a| a.get(i)).map_or(el.y_mm, |p| p.0)
    }

    fn h(&self, i: usize, el: &Element) -> f64 {
        self.at.as_ref().and_then(|a| a.get(i)).map_or(el.height_mm, |p| p.1)
    }

    fn x(&self, i: usize, el: &Element) -> f64 {
        self.across.as_ref().and_then(|a| a.get(i)).map_or(el.x_mm, |p| p.0)
    }

    fn w(&self, i: usize, el: &Element) -> f64 {
        self.across.as_ref().and_then(|a| a.get(i)).map_or(el.width_mm, |p| p.1)
    }
}

/// A group whose header has been printed and whose footer hasn't, by positions in the sorted rows.
#[derive(Clone, Copy)]
struct OpenGroup {
    level: usize,
    start: usize,
    end: usize,
}

/// The rows a band summarises, and the row its fields read.
#[derive(Clone, Copy)]
struct Scope<'a> {
    rows: &'a [usize],
    current: Option<usize>,
    /// The rows formulas summarise when they aren't `rows` (a detail band's group).
    group: Option<&'a [usize]>,
}

impl<'a> Scope<'a> {
    fn new(rows: &'a [usize], current: Option<usize>) -> Self {
        Self { rows, current, group: None }
    }
}

struct Writer<'a> {
    report: &'a Report,
    rows: &'a RowSet,
    params: &'a Params,
    locale: reportcraft_model::LocaleStyle,
    pages: Vec<Page>,
    page: Page,
    y: f64,
    /// Nothing but page and repeated headers on the page yet: no break would help.
    fresh: bool,
    /// Groups open at this point, outermost first.
    open: Vec<OpenGroup>,
    /// The column group and detail bands are going into, its top on this page, and the lowest
    /// point any column reached.
    column: usize,
    column_top: f64,
    column_bottom: f64,
    /// Height of the row of labels being filled (across order).
    row_height: f64,
    /// Items that show the page number, by page.
    page_number_items: Vec<(usize, usize)>,
    /// A band placed asked for a new page after it (`page_break_after_if`): the next band placed
    /// starts one.
    break_after: bool,
    /// Detail rows placed on the page (for `rows_per_page`).
    rows_on_page: u32,
    /// Those rows, in order: what the page footer totals.
    page_rows: Vec<usize>,
    /// Pages where the numbering starts again at 1 (a group numbering its own pages starts on
    /// them), in order.
    restarts: Vec<usize>,
    /// The row being placed (what a page header started now reads) and the last row a band was
    /// drawn for (what a page footer reads).
    next_row: Option<usize>,
    last_row: Option<usize>,
    datasets: &'a Datasets,
    cancel: &'a Cancel,
    files: &'a dyn PictureFiles,
    depth: usize,
    /// The viewer's filters, and the rows before them, for slicers.
    filters: &'a [Filter],
    all: Option<&'a RowSet>,
    /// Placing the report header or footer, whose charts summarise the whole report.
    whole_report: bool,
    /// Where each band or subreport block starts (what a parent cuts a subreport at).
    marks: Vec<Mark>,
    /// How many of `marks` the report header made (a subreport repeats them when asked).
    header_marks: usize,
    /// Per subreport element: its dataset's rows by link key, and the report it lays out.
    link_index: HashMap<usize, HashMap<Vec<String>, Vec<usize>>>,
    child_reports: HashMap<usize, Arc<Report>>,
    /// Formula elements, parsed once (boxed: their address keys the aggregate memo).
    formulas: HashMap<usize, Option<Box<reportcraft_expr::Expr>>>,
    /// Band and element conditions (`visible_if`, page breaks), parsed once (by the address of their text).
    conditions: HashMap<usize, Option<Box<reportcraft_expr::Expr>>>,
    memo: formula::Memo,
    now: Option<chrono::NaiveDateTime>,
    /// For each page, its run's page count from an earlier layout (`TOTALPAGES()`).
    page_totals: Option<Vec<usize>>,
    /// The report's rows in the order they are laid out (what running totals over the report run over).
    order: Vec<usize>,
    /// What readers should know (`Document::warnings`), and the barcode elements already warned about.
    warnings: Vec<String>,
    narrow_barcodes: std::collections::HashSet<usize>,
    /// Embedded pictures cut to their box (`ImageFit::Cover`), by element and box width: cut once
    /// per render, not once per row.
    covers: HashMap<(usize, u64), Option<Picture>>,
    /// The lowest point the bands reached on the page last finished, above its page footer.
    content_bottom: f64,
}

impl<'a> Writer<'a> {
    fn new(report: &'a Report, rows: &'a RowSet, ctx: &Context<'a>) -> Self {
        let locale = reportcraft_model::locale_or_default(&report.locale);
        Self {
            report,
            rows,
            params: ctx.params,
            datasets: ctx.datasets,
            cancel: ctx.cancel,
            files: ctx.files,
            depth: ctx.depth,
            filters: ctx.filters,
            all: ctx.all,
            whole_report: false,
            marks: Vec::new(),
            header_marks: 0,
            link_index: HashMap::new(),
            child_reports: HashMap::new(),
            formulas: HashMap::new(),
            conditions: HashMap::new(),
            memo: formula::Memo::default(),
            now: formula::now(ctx.params),
            page_totals: None,
            locale,
            pages: Vec::new(),
            page: Page::default(),
            y: 0.0,
            fresh: true,
            open: Vec::new(),
            column: 0,
            column_top: 0.0,
            column_bottom: 0.0,
            row_height: 0.0,
            page_number_items: Vec::new(),
            break_after: false,
            rows_on_page: 0,
            page_rows: Vec::new(),
            restarts: Vec::new(),
            next_row: None,
            last_row: None,
            order: Vec::new(),
            warnings: Vec::new(),
            narrow_barcodes: std::collections::HashSet::new(),
            covers: HashMap::new(),
            content_bottom: 0.0,
        }
    }

    fn body_bottom(&self) -> f64 {
        self.report.page.size().1 - self.report.page.margin_mm - self.report.page_footer.height_mm
    }

    fn start_page(&mut self, with_header: bool, order: &[usize]) -> Result<()> {
        if self.pages.len() >= limits::MAX_PAGES {
            return Err(Error::TooLarge(format!("more than {} pages", limits::MAX_PAGES)));
        }
        self.page = Page::default();
        self.y = self.report.page.margin_mm;
        self.rows_on_page = 0;
        self.page_rows.clear();
        self.column = 0;
        self.row_height = 0.0;
        self.column_top = self.y;
        self.column_bottom = self.y;
        if with_header {
            self.page_header();
            self.repeat_headers(order);
        }
        self.fresh = true;
        Ok(())
    }

    /// Groups that continue on a new page or column say so again.
    fn repeat_headers(&mut self, order: &[usize]) {
        let open = self.open.clone();
        for g in open {
            let (Some(group), Some(scope)) = (self.report.groups.get(g.level), order.get(g.start..g.end)) else { continue };
            let scope = Scope::new(scope, order.get(g.start).copied());
            if group.repeat_header && !group.header.is_empty() && self.band_visible(&group.header, scope) {
                let fit = self.fit(&group.header, scope);
                self.draw(&group.header, &fit, scope, true);
                self.y += fit.height;
                self.column_bottom = self.column_bottom.max(self.y);
            }
        }
    }

    fn new_page(&mut self, order: &[usize]) -> Result<()> {
        self.finish_page()?;
        self.start_page(true, order)
    }

    /// Where the body starts on a new page: below the page header and the headers repeated there.
    fn top_after_headers(&self) -> f64 {
        let repeated: f64 =
            self.open.iter().filter_map(|g| self.report.groups.get(g.level)).filter(|g| g.repeat_header).map(|g| g.header.height_mm).sum();
        self.report.page.margin_mm + self.report.page_header.height_mm + repeated
    }

    /// The page header, reading the row the page starts with (a document's letterhead when each
    /// document starts a page). It summarises no rows: the page isn't laid out yet.
    fn page_header(&mut self) {
        let report = self.report;
        let scope = Scope::new(&[], self.next_row);
        // A hidden page header takes no room; nor does one left out of the first page.
        let first = self.pages.is_empty();
        if !(first && report.page_header.hide_on_first_page) && self.band_visible(&report.page_header, scope) {
            let last = self.last_row;
            let fit = self.fit(&report.page_header, scope);
            self.draw(&report.page_header, &fit, scope, false);
            self.last_row = last;
            self.y += fit.height;
        }
        // Columns start below the page header (and below the report header on page one).
        self.column_top = self.y;
        self.column_bottom = self.y;
    }

    fn finish_page(&mut self) -> Result<()> {
        self.content_bottom = self.y.max(self.column_bottom);
        self.y = self.body_bottom();
        let report = self.report;
        // The page footer reads the last row drawn on the page (or before it, on a page that
        // holds none) and totals the detail rows of the page. A hidden one keeps its room: the
        // body ends at the same place on every page.
        let page_rows = std::mem::take(&mut self.page_rows);
        let scope = Scope::new(&page_rows, self.last_row.or(self.next_row));
        let first = self.pages.is_empty();
        if !(first && report.page_footer.hide_on_first_page) && self.band_visible(&report.page_footer, scope) {
            self.draw(&report.page_footer, &Fit::plain(&report.page_footer), scope, false);
        }
        self.pages.push(std::mem::take(&mut self.page));
        Ok(())
    }

    /// Places a band, moving to a new page first when it doesn't fit, unless the page is fresh
    /// (a break wouldn't give it more room, so it is placed rather than looping).
    fn band_in(&mut self, band: &Band, scope: Scope<'_>, order: &[usize]) -> Result<()> {
        self.band_in_keeping(band, scope, order, 0.0)
    }

    /// The height `band` takes for `scope`: none when it is empty or won't show, its grown
    /// height when its text grows.
    fn shown_height(&mut self, band: &Band, scope: Scope<'_>) -> f64 {
        if band.is_empty() || !self.band_visible(band, scope) {
            return 0.0;
        }
        self.fit(band, scope).height
    }

    /// The height of `count` detail rows from `pos` as they will show (hidden rows take no room,
    /// text that grows its grown height), with the group footers and headers between them (at
    /// their design height). `innermost` is the positions of the innermost group `pos` is in,
    /// which the rows' totals read; a row past it reads its own. Also gives the first row's.
    fn rows_height(&mut self, order: &[usize], group_cols: &[usize], (pos, count): (usize, usize), innermost: (usize, usize)) -> (f64, f64) {
        let (report, rows) = (self.report, self.rows);
        let last = pos.saturating_add(count).min(order.len());
        let group = order.get(innermost.0..innermost.1);
        let (mut h, mut first) = (0.0, 0.0);
        for p in pos..last {
            let Some(&row) = order.get(p) else { continue };
            let summary = if (innermost.0..innermost.1).contains(&p) { group } else { None };
            let own = self.shown_height(&report.detail, Scope { group: summary, ..Scope::new(std::slice::from_ref(&row), Some(row)) });
            if p == pos {
                first = own;
            }
            h += own;
            let Some(&next) = order.get(p + 1) else { continue };
            if p + 1 < last {
                let changed = group_cols.iter().position(|&c| rows.value(row_of(rows, row), c) != rows.value(row_of(rows, next), c));
                h += self.bands_between(order, group_cols, p, changed.unwrap_or(group_cols.len()));
            }
        }
        (h, first)
    }

    /// The footers closing after position `p` and the headers opening after it, from the group at
    /// `from` inwards, as they will show (each reads its own group's rows).
    fn bands_between(&mut self, order: &[usize], group_cols: &[usize], p: usize, from: usize) -> f64 {
        let report = self.report;
        let mut h = 0.0;
        for level in (from..group_cols.len()).rev() {
            let Some(g) = report.groups.get(level) else { continue };
            let start = group_start(self.rows, order, p, level, group_cols);
            if let Some(scope) = order.get(start..=p) {
                h += self.shown_height(&g.footer, Scope::new(scope, order.get(p).copied()));
            }
        }
        for level in from..group_cols.len() {
            let Some(g) = report.groups.get(level) else { continue };
            let end = group_end(self.rows, order, p + 1, level, group_cols);
            if let Some(scope) = order.get(p + 1..end) {
                h += self.shown_height(&g.header, Scope::new(scope, order.get(p + 1).copied()));
            }
        }
        h
    }

    /// The height a group's bands take from `start` to `end` (header, nested groups or detail
    /// rows, footer) as they will show, assuming no page break: a band hidden for its rows
    /// (`visible_if`, `hide_when_blank`) takes no room, text that grows its grown height.
    fn group_height(&mut self, order: &[usize], (start, end): (usize, usize), level: usize, group_cols: &[usize]) -> f64 {
        let report = self.report;
        let Some(group) = report.groups.get(level) else { return 0.0 };
        let (Some(rows), Some(&first), Some(&last)) = (order.get(start..end), order.get(start), end.checked_sub(1).and_then(|e| order.get(e))) else {
            return 0.0;
        };
        let mut h = self.shown_height(&group.header, Scope::new(rows, Some(first))) + self.shown_height(&group.footer, Scope::new(rows, Some(last)));
        if level + 1 < group_cols.len() {
            let mut p = start;
            while p < end {
                let e = group_end(self.rows, order, p, level + 1, group_cols).min(end).max(p + 1);
                h += self.group_height(order, (p, e), level + 1, group_cols);
                p = e;
            }
        } else {
            for &row in rows {
                let scope = Scope { group: Some(rows), ..Scope::new(std::slice::from_ref(&row), Some(row)) };
                h += self.shown_height(&report.detail, scope);
            }
        }
        h
    }

    /// `band_in`, moving on first unless `following` millimetres also fit below the band (a band
    /// kept with the next one). A fresh page never moves on, so this can't loop.
    fn band_in_keeping(&mut self, band: &Band, scope: Scope<'_>, order: &[usize], following: f64) -> Result<()> {
        if band.is_empty() || !self.band_visible(band, scope) {
            return Ok(());
        }
        if !self.fresh && (self.take_break_after() || self.band_breaks(band, scope)) {
            self.new_page(order)?;
        }
        let fit = self.fit(band, scope);
        if self.across() {
            // A group band starts a new row of labels and spans the first column.
            self.close_row();
            if !self.fresh && self.y + fit.height + following > self.body_bottom() + 1e-9 {
                self.new_page(order)?;
            }
            self.draw(band, &fit, scope, true);
            self.y += fit.height;
            self.column_bottom = self.column_bottom.max(self.y);
            self.fresh = false;
            self.break_after = self.band_breaks_after(band, scope);
            return Ok(());
        }
        if !self.fresh && self.y + fit.height + following > self.body_bottom() + 1e-9 {
            self.next_column_or_page(true, order)?;
        }
        self.place(band, &fit, scope, true, order, following > 0.0)?;
        self.column_bottom = self.column_bottom.max(self.y);
        self.fresh = false;
        self.break_after = self.band_breaks_after(band, scope);
        Ok(())
    }

    /// Whether a band placed before asked for a new page after it; the request is used up.
    fn take_break_after(&mut self) -> bool {
        std::mem::take(&mut self.break_after)
    }

    /// Moves on to the next column, or the next page after the last column.
    fn next_column_or_page(&mut self, columned: bool, order: &[usize]) -> Result<()> {
        if columned && self.column + 1 < usize::from(self.report.page.columns) {
            self.column += 1;
            self.y = self.column_top;
            self.repeat_headers(order);
            self.fresh = true;
            Ok(())
        } else {
            self.new_page(order)
        }
    }

    /// The left edge of the current column, or of the body.
    fn left(&self, columned: bool) -> f64 {
        let page = &self.report.page;
        let column = if columned { self.column as f64 } else { 0.0 };
        page.margin_mm + column * (page.column_width() + page.column_gap_mm)
    }

    /// The element of a band that flows across pages for this row: its last subreport shown,
    /// else its first cross-tab shown that can grow (another one fits its box).
    fn flowing<'b>(&mut self, band: &'b Band, scope: Scope<'_>) -> Option<(usize, &'b Element)> {
        let mut subreport = None;
        for (i, el) in band.elements.iter().enumerate().filter(|(_, e)| matches!(e.content, Content::Subreport { .. })) {
            if self.element_visible(el, scope) {
                subreport = Some((i, el));
            }
        }
        if subreport.is_some() {
            return subreport;
        }
        let grows = |el: &Element| el.can_grow && matches!(el.content, Content::Crosstab { .. });
        band.elements.iter().enumerate().filter(|(_, el)| grows(el)).find(|(_, el)| self.element_visible(el, scope))
    }

    /// Draws a band at the current height and moves below it, flowing its subreport or its
    /// cross-tab that grows if it has one.
    fn place(&mut self, band: &Band, fit: &Fit, scope: Scope<'_>, columned: bool, order: &[usize], keep: bool) -> Result<()> {
        let (top, item) = (self.y, self.page.items.len());
        let flowing = self.flowing(band, scope);
        // What lies below a subreport or a cross-tab that grows follows it, wherever it ends.
        let cut = flowing.map_or(f64::INFINITY, |(i, el)| fit.y(i, el) + fit.h(i, el));
        self.draw_part(band, fit, scope, columned, (f64::NEG_INFINITY, cut), flowing.map(|(i, _)| i));
        match flowing {
            None => {
                self.marks.push(Mark { item, top, height: fit.height, keep });
                self.y += fit.height;
            }
            Some((i, el)) => {
                self.marks.push(Mark { item, top, height: fit.y(i, el), keep });
                if matches!(el.content, Content::Subreport { .. }) {
                    self.flow_subreport((i, el), band, fit, top, scope, (columned, order))?;
                } else {
                    self.flow_crosstab((i, el), band, fit, top, scope, (columned, order))?;
                }
            }
        }
        Ok(())
    }

    /// Lays a cross-tab that grows out below its band's top: as many of its lines as fit on the
    /// page or in the column, then on the next, its header again at the top of each, its totals
    /// line with its last line. The band ends below it, as below a subreport.
    fn flow_crosstab(
        &mut self,
        (index, el): (usize, &Element),
        band: &Band,
        fit: &Fit,
        top: f64,
        scope: Scope<'_>,
        (columned, order): (bool, &[usize]),
    ) -> Result<()> {
        let mut y = top + fit.y(index, el);
        let (mut moved, mut fresh) = (false, false);
        let (rows, locale) = (scope.group.unwrap_or(scope.rows), self.locale);
        if let Some(table) = crosstab::Table::new(el, self.rows, rows, &locale) {
            let count = table.len().min(crosstab::MAX_GROWN_LINES);
            let more = table.len() - count;
            // Its lines are `per` text lines high, as its totals line; a "… +N" line is one.
            let per = table.per();
            let end = usize::from(more > 0) + if table.has_totals() { per } else { 0 };
            let line = table.line_mm();
            let mut next = 0;
            loop {
                // Text lines below the header that fit above the page's bottom.
                let room = ((self.body_bottom() - y) / line + 1e-9).floor().max(0.0) as usize;
                let (take, last) = crosstab::part_lines(count - next, per, end, room.saturating_sub(1), fresh);
                if take > 0 || last {
                    let area = (self.left(columned) + fit.x(index, el), y, fit.w(index, el));
                    let (items, height) = table.part(area, next..next + take, if last { more } else { 0 }, last);
                    self.marks.push(Mark { item: self.page.items.len(), top: y, height, keep: false });
                    self.page.items.extend(items);
                    y += height;
                    next += take;
                    if last {
                        break;
                    }
                }
                self.next_column_or_page(columned, order)?;
                y = self.y;
                (moved, fresh) = (true, true);
            }
        }
        self.below_flow((index, band, fit), (top, y, moved, fresh), scope, (columned, order))
    }

    /// Lays a subreport out below its band's top, block by block, moving to the next column or
    /// page between blocks as needed. The band ends below the subreport, keeping the room the
    /// band had under the element, and never above the band's own bottom.
    fn flow_subreport(
        &mut self,
        (index, el): (usize, &Element),
        band: &Band,
        fit: &Fit,
        top: f64,
        scope: Scope<'_>,
        (columned, order): (bool, &[usize]),
    ) -> Result<()> {
        let Content::Subreport { report: child, dataset, links, hide_when_empty, repeat_header, .. } = &el.content else { return Ok(()) };
        if self.depth + 1 >= reportcraft_model::MAX_SUBREPORT_DEPTH {
            return Err(Error::TooLarge(format!("reports nest at most {} deep", reportcraft_model::MAX_SUBREPORT_DEPTH)));
        }
        let rows = self.subreport_rows(el, dataset, links, scope)?;
        let (blocks, heads) = if rows.rows.is_empty() && *hide_when_empty {
            (Vec::new(), 0)
        } else {
            let key = std::ptr::from_ref(el) as usize;
            let report = Arc::clone(self.child_reports.entry(key).or_insert_with(|| Arc::new(subreport_report(child, el.width_mm))));
            let ctx = Context {
                datasets: self.datasets,
                params: self.params,
                cancel: self.cancel,
                files: self.files,
                depth: self.depth + 1,
                filters: &[],
                all: None,
            };
            let (blocks, heads, warnings) = subreport_blocks(&report, &rows, &ctx)?;
            // Once per element, whichever of the subreport's runs met it first.
            let what = |w: &str| w.split(" has modules").next().unwrap_or_default().to_owned();
            for w in warnings {
                if !self.warnings.iter().any(|seen| what(seen) == what(&w)) {
                    self.warnings.push(w);
                }
            }
            (blocks, heads)
        };
        // Its titles, again at the top of each page or column it continues on.
        let titles: Vec<Block> = if *repeat_header { blocks.iter().take(heads).cloned().collect() } else { Vec::new() };
        let mut y = top + fit.y(index, el);
        let (mut moved, mut fresh) = (false, false);
        // A block kept with the next one needs room for both (and for the one after, when that
        // is kept too).
        let mut needed: Vec<f64> = blocks.iter().map(|b| b.height).collect();
        for i in (0..blocks.len().saturating_sub(1)).rev() {
            if blocks.get(i).is_some_and(|b| b.keep) {
                let next = needed.get(i + 1).copied().unwrap_or(0.0);
                if let Some(n) = needed.get_mut(i) {
                    *n += next;
                }
            }
        }
        for (i, (block, needed)) in blocks.into_iter().zip(needed).enumerate() {
            if !fresh && y + needed > self.body_bottom() + 1e-9 {
                self.next_column_or_page(columned, order)?;
                y = self.y;
                moved = true;
                fresh = true;
                if i >= heads {
                    for title in titles.iter().cloned() {
                        y = self.place_block(title, self.left(columned) + el.x_mm, y);
                    }
                }
            } else {
                fresh = false;
            }
            y = self.place_block(block, self.left(columned) + el.x_mm, y);
        }
        self.below_flow((index, band, fit), (top, y, moved, fresh), scope, (columned, order))
    }

    /// Draws what lies below the band's element `index` that flowed down to `y` (from the band's
    /// `top`; `moved` on to another page or column, the last of them `fresh`): under its end,
    /// never above where the band put it, on the next page when it doesn't fit. The band ends
    /// below it, keeping the room it had under the element.
    fn below_flow(
        &mut self,
        (index, band, fit): (usize, &Band, &Fit),
        (top, y, moved, fresh): (f64, f64, bool, bool),
        scope: Scope<'_>,
        (columned, order): (bool, &[usize]),
    ) -> Result<()> {
        let Some(el) = band.elements.get(index) else { return Ok(()) };
        let cut = fit.y(index, el) + fit.h(index, el);
        let below = (fit.height - cut).max(0.0);
        let mut tail = if moved { y } else { y.max(top + cut) };
        let has_tail =
            band.elements.iter().enumerate().any(|(i, e)| fit.y(i, e) >= cut && i != index && !matches!(e.content, Content::Subreport { .. }));
        if has_tail && !fresh && tail + below > self.body_bottom() + 1e-9 {
            self.next_column_or_page(columned, order)?;
            tail = self.y;
        }
        let item = self.page.items.len();
        self.y = tail - cut;
        self.draw_part(band, fit, scope, columned, (cut, f64::INFINITY), Some(index));
        let end = tail + below;
        self.marks.push(Mark { item, top: y.min(tail), height: end - y.min(tail), keep: false });
        self.y = end;
        Ok(())
    }

    /// Places one of a subreport's blocks at `left`, `y`; gives the y below it.
    fn place_block(&mut self, block: Block, left: f64, y: f64) -> f64 {
        self.marks.push(Mark { item: self.page.items.len(), top: y, height: block.height, keep: block.keep });
        for mut it in block.items {
            it.x_mm += left;
            it.y_mm += y;
            self.page.items.push(it);
        }
        y + block.height
    }

    /// The subreport's rows: its whole dataset, or with links the rows matching the current row.
    fn subreport_rows(&mut self, el: &Element, dataset: &str, links: &[SubreportLink], scope: Scope<'_>) -> Result<RowSet> {
        let data = Arc::clone(self.datasets.get(dataset).ok_or_else(|| Error::NotFound(format!("subreport dataset `{dataset}` (load it first)")))?);
        if links.is_empty() {
            return Ok((*data).clone());
        }
        let parent_cols = links
            .iter()
            .map(|l| self.rows.column_index(&l.parent).ok_or_else(|| Error::NotFound(format!("subreport link field `{}`", l.parent))))
            .collect::<Result<Vec<_>>>()?;
        let child_cols = links
            .iter()
            .map(|l| data.column_index(&l.child).ok_or_else(|| Error::NotFound(format!("subreport link field `{}` in `{dataset}`", l.child))))
            .collect::<Result<Vec<_>>>()?;
        let empty = RowSet { columns: data.columns.clone(), rows: Vec::new() };
        let Some(current) = scope.current else { return Ok(empty) };
        let parent = row_of(self.rows, current);
        // A missing value links to nothing.
        if parent_cols.iter().any(|&c| self.rows.value(parent, c).is_null()) {
            return Ok(empty);
        }
        let key: Vec<String> = parent_cols.iter().map(|&c| link_key(self.rows.value(parent, c))).collect();
        let index = self.link_index.entry(std::ptr::from_ref(el) as usize).or_insert_with(|| {
            let mut index: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
            for (i, r) in data.rows.iter().enumerate() {
                if child_cols.iter().any(|&c| data.value(r, c).is_null()) {
                    continue;
                }
                index.entry(child_cols.iter().map(|&c| link_key(data.value(r, c))).collect()).or_default().push(i);
            }
            index
        });
        let rows = index.get(&key).map(|ix| ix.iter().filter_map(|&i| data.rows.get(i).cloned()).collect()).unwrap_or_default();
        Ok(RowSet { rows, ..empty })
    }

    fn across(&self) -> bool {
        self.report.page.columns > 1 && self.report.page.column_order == reportcraft_model::ColumnOrder::Across
    }

    /// Leaves the first `n` label positions of the page empty (a partly used sheet): across, row
    /// by row; down, column by column. An error when the page doesn't hold that many.
    fn skip_labels(&mut self, n: usize) -> Result<()> {
        let h = self.report.detail.height_mm;
        if n == 0 || h <= 0.0 {
            return Ok(());
        }
        let columns = usize::from(self.report.page.columns.max(1));
        let per_column = ((self.body_bottom() - self.column_top + EPSILON) / h).floor().max(0.0) as usize;
        let per_page = per_column.saturating_mul(columns);
        if n >= per_page {
            return Err(Error::Invalid(format!("{n} labels to skip, but the first page holds {per_page}")));
        }
        if self.across() {
            self.y += (n / columns) as f64 * h;
            self.column = n % columns;
            self.row_height = if self.column > 0 { h } else { 0.0 };
            self.column_bottom = self.column_bottom.max(self.y + self.row_height);
        } else {
            self.column = n / per_column;
            self.y = self.column_top + (n % per_column) as f64 * h;
            let filled = if self.column > 0 { self.column_top + per_column as f64 * h } else { self.y };
            self.column_bottom = self.column_bottom.max(filled);
        }
        self.rows_on_page = u32::try_from(n).unwrap_or(u32::MAX);
        Ok(())
    }

    /// Moves below a partly filled row of labels.
    fn close_row(&mut self) {
        if self.column > 0 {
            self.y += self.row_height;
            self.column = 0;
        }
        self.row_height = 0.0;
    }

    /// Places a detail band: down a column, or in the next cell of a row of labels.
    fn detail(&mut self, band: &Band, scope: Scope<'_>, order: &[usize], following: f64) -> Result<()> {
        if band.is_empty() || !self.band_visible(band, scope) {
            return Ok(());
        }
        // A page that holds as many rows as the band allows is full.
        if !self.fresh && self.rows_full() {
            self.new_page(order)?;
        }
        if !self.across() {
            self.band_in_keeping(band, scope, order, following)?;
            self.rows_on_page = self.rows_on_page.saturating_add(1);
            self.page_rows.extend(scope.current);
            return Ok(());
        }
        if !self.fresh && (self.take_break_after() || self.band_breaks(band, scope)) {
            self.new_page(order)?;
        }
        let fit = self.fit(band, scope);
        if self.column == 0 && !self.fresh && self.y + fit.height > self.body_bottom() + 1e-9 {
            self.new_page(order)?;
        }
        self.draw(band, &fit, scope, true);
        self.row_height = self.row_height.max(fit.height);
        self.column_bottom = self.column_bottom.max(self.y + self.row_height);
        self.fresh = false;
        self.rows_on_page = self.rows_on_page.saturating_add(1);
        self.page_rows.extend(scope.current);
        self.break_after = self.band_breaks_after(band, scope);
        self.column += 1;
        if self.column >= usize::from(self.report.page.columns) {
            self.close_row();
        }
        Ok(())
    }

    /// Places a band that spans the page (report header or footer) below every column.
    fn full_band(&mut self, band: &Band, scope: Scope<'_>, order: &[usize]) -> Result<()> {
        if band.is_empty() || !self.band_visible(band, scope) {
            return Ok(());
        }
        self.close_row();
        self.y = self.y.max(self.column_bottom);
        self.column = 0;
        let fit = self.fit(band, scope);
        if !self.fresh && (self.take_break_after() || self.band_breaks(band, scope) || self.y + fit.height > self.body_bottom() + 1e-9) {
            self.new_page(order)?;
        }
        self.place(band, &fit, scope, false, order, band.keep_with_next)?;
        self.column_top = self.y;
        self.column_bottom = self.y;
        self.fresh = false;
        self.break_after = self.band_breaks_after(band, scope);
        Ok(())
    }

    /// Closes the open groups from the innermost down to `level`, at the row before `pos`.
    fn close_groups(&mut self, order: &[usize], pos: usize, level: usize) -> Result<()> {
        let last = pos.checked_sub(1).and_then(|p| order.get(p)).copied();
        while let Some(g) = self.open.last().copied().filter(|g| g.level >= level) {
            if g.level == 0 {
                self.fill_rows();
            }
            let footer = self.report.groups.get(g.level).map(|gr| &gr.footer);
            if let (Some(footer), Some(scope)) = (footer, order.get(g.start..pos)) {
                self.band_in(footer, Scope::new(scope, last), order)?;
            }
            self.open.pop();
        }
        Ok(())
    }

    /// Whether the page holds as many detail rows as the band allows: a group starting now
    /// starts on the next page, rather than leaving its header alone at the bottom of this one.
    fn rows_full(&self) -> bool {
        self.report.detail.rows_per_page.is_some_and(|n| self.rows_on_page >= n)
    }

    /// Blank detail rows, lines and boxes only, up to the band's rows per page (`fill_rows`), as
    /// many as fit above the page footer; on a page of one column, never in a subreport.
    fn fill_rows(&mut self) {
        let band = &self.report.detail;
        let Some(n) = band.rows_per_page.filter(|_| band.fill_rows && self.depth == 0 && self.report.page.columns <= 1) else { return };
        let blank = Band {
            height_mm: band.height_mm,
            elements: band.elements.iter().filter(|e| matches!(e.content, Content::Line { .. } | Content::Rect { .. })).cloned().collect(),
            ..Band::default()
        };
        let fit = Fit::plain(&blank);
        self.close_row();
        self.y = self.y.max(self.column_bottom);
        while self.rows_on_page < n && self.rows_on_page > 0 && self.y + fit.height <= self.body_bottom() + 1e-9 {
            self.draw(&blank, &fit, Scope::new(&[], None), false);
            self.y += fit.height;
            self.rows_on_page += 1;
        }
        self.column_top = self.y;
        self.column_bottom = self.y;
    }

    /// Draws a band at the current height; `columned` bands go into the current column.
    fn draw(&mut self, band: &Band, fit: &Fit, scope: Scope<'_>, columned: bool) {
        self.draw_part(band, fit, scope, columned, (f64::NEG_INFINITY, f64::INFINITY), None);
    }

    /// Draws the band's elements whose top is from `from` to before `to` (millimetres in the band).
    fn draw_part(&mut self, band: &Band, fit: &Fit, scope: Scope<'_>, columned: bool, (from, to): (f64, f64), flowing: Option<usize>) {
        if scope.current.is_some() {
            self.last_row = scope.current;
        }
        let page = &self.report.page;
        let column = if columned { self.column as f64 } else { 0.0 };
        let left = page.margin_mm + column * (page.column_width() + page.column_gap_mm);
        for (i, el) in band.elements.iter().enumerate().filter(|(i, e)| (from..to).contains(&fit.y(*i, e))) {
            if !self.element_visible(el, scope) {
                continue;
            }
            let (y, height) = (self.y + fit.y(i, el), fit.h(i, el));
            let (x, width) = (left + fit.x(i, el), fit.w(i, el));
            if matches!(el.content, Content::PageNumber) {
                self.page_number_items.push((self.pages.len(), self.page.items.len()));
            }
            if matches!(el.content, Content::Subreport { .. }) || flowing == Some(i) {
                // Laid out by `place`, below the band's top.
                continue;
            }
            if let Content::Barcode { .. } = &el.content {
                self.barcode(el, scope, (x, y, width));
                continue;
            }
            if let Content::Image { .. } = &el.content {
                self.image(el, scope, (x, y, width));
                continue;
            }
            if let Content::Crosstab { .. } = &el.content {
                let items = crosstab::draw(el, self.rows, scope.group.unwrap_or(scope.rows), (x, y, width), &self.locale);
                self.page.items.extend(items);
                continue;
            }
            if let Content::Slicer { .. } = &el.content {
                let items = slicer::draw(el, self.all.unwrap_or(self.rows), self.filters, (x, y, width), &self.locale);
                self.page.items.extend(items);
                continue;
            }
            if let Content::Kpi { target, .. } = &el.content {
                let target = match target {
                    Some(reportcraft_model::Target::Value(t)) => Some(*t),
                    Some(reportcraft_model::Target::Formula(f)) => self.value_of(f, scope).and_then(|v| number_of(&v)),
                    None => None,
                };
                let items = kpi::draw(el, (self.rows, scope.group.unwrap_or(scope.rows)), target, (x, y, width), &self.locale);
                self.page.items.extend(items);
                continue;
            }
            if let Content::Chart { .. } = &el.content {
                let items = self.chart(el, scope.group.unwrap_or(scope.rows), (x, y, width));
                self.page.items.extend(items);
                continue;
            }
            let (text, cell) = self.text_of(el, scope);
            let style = self.style_of(el, scope);
            if el.can_grow && is_text(&el.content) {
                let lines = measure::wrap(&text, width, style.size_pt, style.bold, MAX_GROWN_LINES);
                if lines.len() > 1 {
                    let pitch = measure::line_mm(style.size_pt);
                    for (k, line) in lines.into_iter().enumerate() {
                        self.page.items.push(Item {
                            shape: None,
                            x_mm: x,
                            y_mm: y + k as f64 * pitch,
                            width_mm: width,
                            height_mm: pitch,
                            style,
                            text: line,
                            cell: None,
                            pick: None,
                            chart: None,
                            angle: None,
                        });
                    }
                    continue;
                }
            }
            let shape = match &el.content {
                Content::Line { thickness_mm, color } => Some(Shape::Line { thickness_mm: *thickness_mm, color: color.clone() }),
                Content::Rect { border_mm, border_color, fill } => {
                    Some(Shape::Rect { border_mm: *border_mm, border_color: border_color.clone(), fill: fill.clone() })
                }
                _ => None,
            };
            self.page.items.push(Item {
                shape,
                x_mm: x,
                y_mm: y,
                width_mm: width,
                height_mm: height,
                style,
                text,
                cell,
                pick: None,
                chart: None,
                angle: None,
            });
        }
    }

    /// A barcode element: the symbol, the text under a linear one, or the value as text when the
    /// symbology can't hold it.
    fn barcode(&mut self, el: &reportcraft_model::Element, scope: Scope<'_>, (x, y, width): (f64, f64, f64)) {
        let Content::Barcode { symbology, field, text, show_text, ec_level, check } = &el.content else { return };
        let value = match (field, text) {
            (Some(f), _) => match (self.rows.column_index(f), scope.current) {
                (Some(c), Some(r)) => self.rows.value(row_of(self.rows, r), c).to_string(),
                _ => String::new(),
            },
            (None, Some(t)) => t.clone(),
            (None, None) => String::new(),
        };
        let item = |y_mm: f64, height_mm: f64, text: String, shape: Option<Shape>| Item {
            x_mm: x,
            y_mm,
            width_mm: width,
            height_mm,
            style: el.style,
            text,
            shape,
            cell: None,
            pick: None,
            chart: None,
            angle: None,
        };
        if value.trim().is_empty() {
            return;
        }
        let symbol = match reportcraft_barcode::encode_with(*symbology, &value, *ec_level, *check) {
            Ok(s) => s,
            Err(_) => {
                self.page.items.push(item(y, el.height_mm, value, None));
                return;
            }
        };
        let bars_height = reportcraft_barcode::bars_height(symbology.is_linear(), *show_text, el.height_mm);
        let with_text = bars_height < el.height_mm;
        self.check_module(el, &symbol, (width, bars_height));
        let modules = symbol.modules.iter().map(|&d| if d { '1' } else { '0' }).collect();
        let shape = Shape::Barcode { columns: symbol.columns, rows: symbol.rows, quiet: symbol.quiet, modules };
        self.page.items.push(item(y, bars_height, String::new(), Some(shape)));
        if with_text {
            let mut under = item(y + bars_height, BARCODE_TEXT_MM, symbol.text, None);
            under.style.size_pt = 8.0;
            under.style.align = reportcraft_model::Align::Center;
            self.page.items.push(under);
        }
    }

    /// Warns, once per element, when a barcode's modules come out narrower than a printer renders
    /// (as the writers draw them: a linear code across its width, a matrix code in a square).
    fn check_module(&mut self, el: &Element, symbol: &reportcraft_barcode::Symbol, (width, height): (f64, f64)) {
        let module = symbol.module_mm(width, height);
        let key = std::ptr::from_ref(el) as usize;
        if module.is_finite() && module + EPSILON < MIN_BARCODE_MODULE_MM && self.narrow_barcodes.insert(key) {
            let Content::Barcode { symbology, .. } = &el.content else { return };
            self.warnings.push(format!(
                "a {symbology:?} barcode at {:.0}, {:.0} mm in its band has modules {module:.2} mm wide (printers need about {MIN_BARCODE_MODULE_MM} mm): widen the element or shorten the value",
                el.x_mm, el.y_mm
            ));
        }
    }

    /// An image element: its picture, fitted to the element's box; nothing when the value is
    /// blank or not a picture.
    fn image(&mut self, el: &Element, scope: Scope<'_>, (x, y, width): (f64, f64, f64)) {
        let Content::Image { data, field, fit, anchor } = &el.content else { return };
        let picture = match (data, field) {
            (Some(d), _) => Picture::of(d).ok(),
            (None, Some(f)) => match (self.rows.column_index(f), scope.current) {
                (Some(c), Some(r)) => match self.rows.value(row_of(self.rows, r), c) {
                    // Base64 or a `data:` URI, else a file the caller may read (a relative path).
                    Value::Text(t) if !t.trim().is_empty() => Picture::from_text(t).ok().or_else(|| self.files.read(t.trim())),
                    _ => None,
                },
                _ => None,
            },
            (None, None) => None,
        };
        let Some(mut p) = picture else { return };
        if *fit == ImageFit::Cover {
            // A picture read from a field is new each row: only embedded ones are kept.
            let cut = match data {
                Some(_) => self
                    .covers
                    .entry((std::ptr::from_ref(el) as usize, width.to_bits()))
                    .or_insert_with(|| covered(p.clone(), *anchor, width, el.height_mm))
                    .clone(),
                None => covered(p.clone(), *anchor, width, el.height_mm),
            };
            // A picture that can't be decoded goes as it is, kept in proportion: the writers
            // say it is damaged.
            match cut {
                Some(cut) => p = cut,
                None => {
                    let (dx, dy, w, h) = fitted(ImageFit::Contain, *anchor, width, el.height_mm, p.width_px, p.height_px);
                    return self.push_picture(el, p, (x + dx, y + dy, w, h));
                }
            }
        }
        let (dx, dy, width_mm, height_mm) = match fit {
            ImageFit::Cover => (0.0, 0.0, width, el.height_mm),
            _ => fitted(*fit, *anchor, width, el.height_mm, p.width_px, p.height_px),
        };
        self.push_picture(el, p, (x + dx, y + dy, width_mm, height_mm));
    }

    fn push_picture(&mut self, el: &Element, p: Picture, (x_mm, y_mm, width_mm, height_mm): (f64, f64, f64, f64)) {
        self.page.items.push(Item {
            x_mm,
            y_mm,
            width_mm,
            height_mm,
            style: el.style,
            text: String::new(),
            shape: Some(Shape::Image { format: p.format, width_px: p.width_px, height_px: p.height_px, data: p.data }),
            cell: None,
            pick: None,
            chart: None,
            angle: None,
        });
    }

    /// The text an element shows and the typed value behind it, its formula parsed once.
    fn text_of(&mut self, el: &Element, scope: Scope<'_>) -> (String, Option<Cell>) {
        if let Content::Formula { expression } = &el.content {
            self.formulas.entry(std::ptr::from_ref(&el.content) as usize).or_insert_with(|| reportcraft_expr::parse(expression).ok().map(Box::new));
        }
        self.eval(&el.content, el.format.as_ref(), scope)
    }

    /// Where a band's elements go for this row, and how tall it is: boxes of a row whose elements
    /// are all hidden give their width to the others; text that can grow takes the lines it wraps
    /// to (at its width there), and what lies below it moves down as much; in a band that can
    /// shrink, the strips only undrawn elements cover close up.
    fn fit(&mut self, band: &Band, scope: Scope<'_>) -> Fit {
        let flows = band.elements.iter().any(|e| e.flow.is_some());
        if !band.can_shrink && !flows && !band.elements.iter().any(|e| e.can_grow) {
            return Fit::plain(band);
        }
        let shown: Vec<bool> = band.elements.iter().map(|el| self.element_visible(el, scope)).collect();
        let across = if flows { flow::across(band, &shown) } else { None };
        let mut spans = Vec::with_capacity(band.elements.len());
        for (i, el) in band.elements.iter().enumerate() {
            let mut span = Span { y: el.y_mm, h: el.height_mm, grown: el.height_mm, kept: shown.get(i).copied().unwrap_or(true) };
            if span.kept && is_text(&el.content) && (el.can_grow || band.can_shrink) {
                let (text, _) = self.text_of(el, scope);
                if band.can_shrink && text.trim().is_empty() {
                    span.kept = false;
                } else if el.can_grow {
                    let style = self.style_of(el, scope);
                    let width = across.as_ref().and_then(|a| a.get(i)).map_or(el.width_mm, |p| p.1);
                    let lines = measure::wrap(&text, width, style.size_pt, style.bold, MAX_GROWN_LINES).len();
                    if lines > 1 {
                        span.grown = el.height_mm.max(lines as f64 * measure::line_mm(style.size_pt));
                    }
                }
            }
            spans.push(span);
        }
        Fit { across, ..Fit::of(band, &spans) }
    }

    /// A chart over `summary`. A chart of the report header or footer whose category or series
    /// the viewer filters on shows every category and series, over the rows the other filters
    /// keep, and fades those its filters leave out: the chart a filter was picked from stays
    /// readable, as in dashboards.
    fn chart(&self, el: &Element, summary: &[usize], area: (f64, f64, f64)) -> Vec<Item> {
        let plain = || chart::draw(el, self.rows, summary, area, &self.locale, chart::Kept::default());
        let (Content::Chart { category, series, more_values, chart: kind, .. }, Some(all)) = (&el.content, self.all) else { return plain() };
        if !self.whole_report {
            return plain();
        }
        let picked = |field: &str| all.column_index(field).and_then(|_| self.filters.iter().find(|f| f.field.eq_ignore_ascii_case(field)));
        let on_category = picked(category);
        // Several value fields are the series: no field's filter fades them.
        let on_series = series.as_deref().filter(|_| *kind != ChartKind::Pie && more_values.is_empty()).and_then(picked);
        if on_category.is_none() && on_series.is_none() {
            return plain();
        }
        let own = |f: &Filter| [on_category, on_series].into_iter().flatten().any(|o| o.field.eq_ignore_ascii_case(&f.field));
        let others: Vec<Filter> = self.filters.iter().filter(|f| !own(f)).cloned().collect();
        let base = filtered(all, &others);
        let set = base.as_ref().unwrap_or(all);
        let every: Vec<usize> = (0..set.rows.len()).collect();
        let kept = chart::Kept { categories: on_category.map(|f| f.values.as_slice()), series: on_series.map(|f| f.values.as_slice()) };
        chart::draw(el, set, &every, area, &self.locale, kept)
    }

    /// The text an element shows, and the typed value behind it when there is one.
    fn eval(&self, content: &Content, format: Option<&reportcraft_model::Format>, scope: Scope<'_>) -> (String, Option<Cell>) {
        let column = |field: &str| self.rows.column_index(field);
        let none = || (String::new(), None);
        match content {
            Content::Text { text } => (text.clone(), None),
            Content::Field { field } => match (column(field), scope.current) {
                (Some(c), Some(r)) => self.typed(self.rows.value(row_of(self.rows, r), c).clone(), format),
                _ => none(),
            },
            Content::Aggregate { function, field } => match column(field) {
                Some(c) => {
                    let total = aggregate(*function, scope.rows.iter().map(|&r| self.rows.value(row_of(self.rows, r), c)));
                    // A count is a count: a currency or date format on the field doesn't apply to it.
                    let format = if *function == AggregateFn::Count { None } else { format };
                    self.typed(total, format)
                }
                None => none(),
            },
            Content::Parameter { name } => {
                let raw = self
                    .params
                    .get(name)
                    .cloned()
                    .or_else(|| self.report.parameters.iter().find(|p| &p.name == name).and_then(|p| p.default.clone()));
                raw.map(|r| self.typed(Value::Text(r), format)).unwrap_or_else(none)
            }
            Content::Formula { .. } => {
                // Parsed by `draw`; a report that passed validation always parses.
                let Some(Some(expr)) = self.formulas.get(&(std::ptr::from_ref(content) as usize)) else { return none() };
                let env = formula::BandEnv {
                    report: self.report,
                    rows: self.rows,
                    current: scope.current,
                    summary: scope.group.unwrap_or(scope.rows),
                    order: &self.order,
                    pages: self.page_numbers(),
                    params: self.params,
                    now: self.now,
                    memo: &self.memo,
                    locale: reportcraft_expr::Locale { decimal: self.locale.decimal, group: self.locale.group, names: self.locale.names },
                };
                self.typed(formula::to_value(reportcraft_expr::evaluate(expr, &env)), format)
            }
            Content::RefreshedAt | Content::PrintedAt => {
                let key = if matches!(content, Content::RefreshedAt) { REFRESHED_AT } else { PRINTED_AT };
                let default = reportcraft_model::Format::Date { pattern: Some(format!("{} %H:%M", self.locale.date_pattern)), from: None };
                self.params.get(key).map(|t| self.typed(Value::Text(t.clone()), Some(format.unwrap_or(&default)))).unwrap_or_else(none)
            }
            Content::PageNumber
            | Content::Line { .. }
            | Content::Rect { .. }
            | Content::Barcode { .. }
            | Content::Image { .. }
            | Content::Subreport { .. }
            | Content::Chart { .. }
            | Content::Kpi { .. }
            | Content::Slicer { .. }
            | Content::Crosstab { .. } => none(),
        }
    }

    /// Whether a condition formula holds for `scope`: `Some(true)` for TRUE or a non-zero
    /// number, `Some(false)` for FALSE, 0 or a blank, `None` for anything else (an error, text).
    fn holds(&mut self, condition: &String, scope: Scope<'_>) -> Option<bool> {
        match self.value_of(condition, scope)? {
            reportcraft_expr::Val::Bool(b) => Some(b),
            reportcraft_expr::Val::Number(n) => Some(n != 0.0),
            reportcraft_expr::Val::Blank => Some(false),
            _ => None,
        }
    }

    /// The style an element is drawn with: its own, with the colours its formulas give for
    /// `scope` (a result that isn't a colour keeps the style's) and the weight `bold_if` decides.
    fn style_of(&mut self, el: &Element, scope: Scope<'_>) -> TextStyle {
        let mut style = el.style;
        let mut colour = |formula: &Option<String>| match formula {
            Some(f) => match self.value_of(f, scope) {
                Some(reportcraft_expr::Val::Text(t)) => reportcraft_model::Color::parse(t.trim()),
                _ => None,
            },
            None => None,
        };
        if let Some(c) = colour(&el.color_formula) {
            style.color = Some(c);
        }
        if let Some(c) = colour(&el.background_formula) {
            style.background = Some(c);
        }
        // Bold decides the text's width too: grown text is measured with this style.
        if let Some(bold) = el.bold_if.as_ref().and_then(|f| self.holds(f, scope)) {
            style.bold = bold;
        }
        style
    }

    /// A band formula's value for `scope` (`visible_if`, a colour formula…), parsed once.
    fn value_of(&mut self, formula: &String, scope: Scope<'_>) -> Option<reportcraft_expr::Val> {
        let key = std::ptr::from_ref(formula) as usize;
        self.conditions.entry(key).or_insert_with(|| reportcraft_expr::parse(formula).ok().map(Box::new));
        let expr = self.conditions.get(&key)?.as_deref()?;
        let env = formula::BandEnv {
            report: self.report,
            rows: self.rows,
            current: scope.current,
            summary: scope.group.unwrap_or(scope.rows),
            order: &self.order,
            pages: self.page_numbers(),
            params: self.params,
            now: self.now,
            memo: &self.memo,
            locale: reportcraft_expr::Locale { decimal: self.locale.decimal, group: self.locale.group, names: self.locale.names },
        };
        Some(reportcraft_expr::evaluate(expr, &env))
    }

    /// A band is printed unless its `visible_if` says otherwise (an error shows it).
    fn band_visible(&mut self, band: &Band, scope: Scope<'_>) -> bool {
        band.visible_if.as_ref().is_none_or(|c| self.holds(c, scope).unwrap_or(true)) && !(band.hide_when_blank && self.band_blank(band, scope))
    }

    /// Whether every element of `band` showing data (a field, formula, total or parameter, a
    /// barcode or picture read from a field, a chart, cross-tab or subreport) comes out blank or
    /// hidden, and there is one. Fixed text, lines and boxes don't count. A chart or cross-tab is
    /// blank with no rows to sum up, a subreport with no rows (its titles alone are no data).
    fn band_blank(&mut self, band: &Band, scope: Scope<'_>) -> bool {
        let mut any = false;
        for el in &band.elements {
            let blank = match &el.content {
                Content::Field { .. } | Content::Formula { .. } | Content::Aggregate { .. } | Content::Parameter { .. } => {
                    !self.element_visible(el, scope) || self.text_of(el, scope).0.trim().is_empty()
                }
                Content::Barcode { field: Some(field), .. } | Content::Image { field: Some(field), .. } => {
                    !self.element_visible(el, scope) || self.field_blank(field, scope)
                }
                Content::Chart { .. } => {
                    !self.element_visible(el, scope) || chart::table(el, self.rows, scope.group.unwrap_or(scope.rows)).categories.is_empty()
                }
                Content::Kpi { .. } => !self.element_visible(el, scope) || scope.group.unwrap_or(scope.rows).is_empty(),
                Content::Crosstab { rows, columns, value, .. } => {
                    let known = [rows, columns, value].into_iter().all(|f| self.rows.column_index(f).is_some());
                    !self.element_visible(el, scope) || !known || scope.group.unwrap_or(scope.rows).is_empty()
                }
                Content::Subreport { dataset, links, .. } => !self.element_visible(el, scope) || self.subreport_empty(el, dataset, links, scope),
                _ => continue,
            };
            if !blank {
                return false;
            }
            any = true;
        }
        any
    }

    /// Whether a subreport has no rows for the current row. A dataset or link that can't be found
    /// is not blank: the render then says what is missing.
    fn subreport_empty(&mut self, el: &Element, dataset: &str, links: &[SubreportLink], scope: Scope<'_>) -> bool {
        if links.is_empty() {
            return self.datasets.get(dataset).is_some_and(|d| d.rows.is_empty());
        }
        self.subreport_rows(el, dataset, links, scope).is_ok_and(|r| r.rows.is_empty())
    }

    /// Whether the current row has no value in `field` (or the field is unknown).
    fn field_blank(&self, field: &str, scope: Scope<'_>) -> bool {
        let (Some(c), Some(r)) = (self.rows.column_index(field), scope.current) else { return true };
        match self.rows.value(row_of(self.rows, r), c) {
            Value::Null => true,
            Value::Text(t) => t.trim().is_empty(),
            _ => false,
        }
    }

    /// A band starts a new page when its `page_break_before_if` holds (an error doesn't break).
    fn band_breaks(&mut self, band: &Band, scope: Scope<'_>) -> bool {
        band.page_break_before_if.as_ref().is_some_and(|c| self.holds(c, scope).unwrap_or(false))
    }

    /// A band asks for a new page after it when its `page_break_after_if` holds (an error doesn't).
    fn band_breaks_after(&mut self, band: &Band, scope: Scope<'_>) -> bool {
        band.page_break_after_if.as_ref().is_some_and(|c| self.holds(c, scope).unwrap_or(false))
    }

    fn element_visible(&mut self, el: &Element, scope: Scope<'_>) -> bool {
        el.visible_if.as_ref().is_none_or(|c| self.holds(c, scope).unwrap_or(true))
    }

    /// A value's text with `format`, keeping numbers, booleans and dates (text under a date
    /// format) typed, unless the format writes them as words.
    fn typed(&self, value: Value, format: Option<&reportcraft_model::Format>) -> (String, Option<Cell>) {
        // A date stored as a number becomes the date it stands for, for spreadsheets too.
        let value = match format {
            Some(reportcraft_model::Format::Date { from: Some(kind), .. }) => format::stored_date(&value, *kind).map_or(value, Value::Text),
            _ => value,
        };
        let text = format::write(&value, format, &self.locale);
        // A yes/no value stays a boolean for spreadsheets, with the words this report shows on
        // each side (the language's when the format names none), so Excel can show them too.
        if let Some(reportcraft_model::Format::Boolean { true_text, false_text }) = format {
            let words = reportcraft_model::Format::Boolean {
                true_text: Some(true_text.clone().unwrap_or_else(|| self.locale.yes.to_owned())),
                false_text: Some(false_text.clone().unwrap_or_else(|| self.locale.no.to_owned())),
            };
            return (text, format::truth(&value).map(|b| Cell { value: Value::Bool(b), format: Some(words) }));
        }
        // A text format writes words: spreadsheets get them, as the report shows.
        let words = matches!(format, Some(reportcraft_model::Format::Text { .. }));
        let keep = match &value {
            Value::Int(_) | Value::Number(_) | Value::Bool(_) => !words,
            Value::Text(_) => matches!(format, Some(reportcraft_model::Format::Date { .. })),
            Value::Null => false,
        };
        (text, keep.then(|| Cell { value, format: format.cloned() }))
    }

    /// The page `page` (counted from 0) is in its run of pages numbered together: from the last
    /// restart at or before it.
    fn number_of(&self, page: usize) -> usize {
        page - self.restarts.iter().rev().find(|&&r| r <= page).copied().unwrap_or(0) + 1
    }

    /// For each page, how many pages its run of pages numbered together has.
    fn run_totals(&self) -> Vec<usize> {
        let count = self.pages.len();
        (0..count)
            .map(|page| {
                let first = self.restarts.iter().rev().find(|&&r| r <= page).copied().unwrap_or(0);
                let next = self.restarts.iter().find(|&&r| r > page).copied().unwrap_or(count);
                next.saturating_sub(first)
            })
            .collect()
    }

    /// `PAGENUMBER()` and `TOTALPAGES()` for the page being laid out; neither in a subreport
    /// (laid out on a page of its own, then cut and placed).
    fn page_numbers(&self) -> (Option<usize>, Option<usize>) {
        if self.depth > 0 {
            return (None, None);
        }
        let page = self.pages.len();
        (Some(self.number_of(page)), self.page_totals.as_ref().and_then(|t| t.get(page).copied()))
    }

    fn into_document(mut self) -> Document {
        let totals = self.run_totals();
        for (page, item) in std::mem::take(&mut self.page_number_items) {
            let text = format!("{} / {}", self.number_of(page), totals.get(page).copied().unwrap_or(0));
            if let Some(it) = self.pages.get_mut(page).and_then(|p| p.items.get_mut(item)) {
                it.text = text;
            }
        }
        let (width_mm, height_mm) = self.report.page.size();
        Document {
            title: self.report.title.clone(),
            width_mm,
            height_mm,
            margin_mm: self.report.page.margin_mm,
            pages: self.pages,
            warnings: self.warnings,
            locale: self.report.locale.clone(),
        }
    }
}

pub(crate) fn aggregate<'v>(function: AggregateFn, values: impl Iterator<Item = &'v Value>) -> Value {
    let present: Vec<&Value> = values.filter(|v| !v.is_null()).collect();
    if function == AggregateFn::Count {
        return Value::Int(i64::try_from(present.len()).unwrap_or(i64::MAX));
    }
    let nums: Vec<f64> = present.iter().filter_map(|v| v.as_f64()).collect();
    if nums.is_empty() {
        return Value::Null;
    }
    let n = match function {
        AggregateFn::Sum => nums.iter().sum(),
        AggregateFn::Avg => nums.iter().sum::<f64>() / nums.len() as f64,
        AggregateFn::Min => nums.iter().copied().fold(f64::INFINITY, f64::min),
        AggregateFn::Max => nums.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        AggregateFn::Count => 0.0,
    };
    if n.is_finite() { Value::Number(n) } else { Value::Null }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reportcraft_core::{Column, FieldType};
    use reportcraft_model::{Align, Element, Group};

    fn el(content: Content) -> Element {
        Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 50.0,
            height_mm: 5.0,
            style: TextStyle::default(),
            content,
            format: None,
            visible_if: None,
            background_formula: None,
            color_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        }
    }

    fn rows() -> RowSet {
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        RowSet {
            columns: vec![col("branch", FieldType::Text), col("amount", FieldType::Number)],
            rows: vec![
                vec![Value::Text("Lyon".into()), Value::Number(10.0)],
                vec![Value::Text("Paris".into()), Value::Number(5.0)],
                vec![Value::Text("Lyon".into()), Value::Number(2.5)],
            ],
        }
    }

    fn texts(doc: &Document) -> Vec<String> {
        doc.pages.iter().flat_map(|p| p.items.iter().map(|i| i.text.clone())).filter(|t| !t.is_empty()).collect()
    }

    #[test]
    fn groups_sort_and_total() {
        let mut r = Report::new("t");
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band {
                height_mm: 6.0,
                elements: vec![el(Content::Field { field: "branch".into() })],
                page_break_before_if: None,
                visible_if: None,
                keep_with_next: false,
                can_shrink: false,
                page_break_after_if: None,
                rows_per_page: None,
                hide_on_first_page: false,
                hide_when_blank: false,
                fill_rows: false,
            },
            footer: Band {
                height_mm: 6.0,
                elements: vec![el(Content::Aggregate { function: AggregateFn::Sum, field: "amount".into() })],
                page_break_before_if: None,
                visible_if: None,
                keep_with_next: false,
                can_shrink: false,
                page_break_after_if: None,
                rows_per_page: None,
                hide_on_first_page: false,
                hide_when_blank: false,
                fill_rows: false,
            },
            restart_page_numbers: false,
            min_rows: None,
        });
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Field { field: "amount".into() })],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        r.report_footer = Band {
            height_mm: 6.0,
            elements: vec![el(Content::Aggregate { function: AggregateFn::Sum, field: "amount".into() })],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(texts(&doc), ["Lyon", "10", "2.5", "12.5", "Paris", "5", "5", "17.5"]);
    }

    #[test]
    fn breaks_pages_and_numbers_them() {
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        r.page_footer = Band {
            height_mm: 5.0,
            elements: vec![el(Content::PageNumber)],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        r.detail = Band {
            height_mm: 15.0,
            elements: vec![el(Content::Field { field: "branch".into() })],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(doc.pages.len(), 2);
        assert!(texts(&doc).contains(&"2 / 2".to_owned()));
    }

    #[test]
    fn page_headers_read_the_first_row_of_their_page_and_footers_the_last() {
        let band = |h: f64, field: &str| Band {
            height_mm: h,
            elements: vec![el(Content::Field { field: field.into() })],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        // 60 - 2 * 10 - 5 - 5 = 30 mm of body: one 20 mm row per page.
        r.page_header = band(5.0, "branch");
        r.page_footer = band(5.0, "amount");
        r.detail = band(20.0, "amount");
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: true,
            header: Band::default(),
            // Too tall to fit under a row: it starts a page of its own.
            footer: band(15.0, "branch"),
            restart_page_numbers: false,
            min_rows: None,
        });
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        let pages: Vec<Vec<String>> = doc.pages.iter().map(|p| p.items.iter().map(|i| i.text.clone()).collect()).collect();
        // Lyon's footer goes to the next page with the row after it, but belongs to Lyon.
        assert_eq!(
            pages,
            [vec!["Lyon", "10", "10"], vec!["Lyon", "2.5", "2.5"], vec!["Lyon", "Lyon", "2.5"], vec!["Paris", "5", "5"], vec!["Paris", "Paris", "5"]]
        );
        // A page header hidden on a field of its row.
        r.page_header.visible_if = Some("[branch] = \"Paris\"".into());
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(texts(&doc).iter().filter(|t| *t == "Paris").count(), 3, "Paris's pages only: two headers and the group footer");
    }

    #[test]
    fn a_fitted_page_is_as_tall_as_its_content() {
        let band = |h: f64, content: Content| Band { height_mm: h, elements: vec![el(content)], ..Band::default() };
        let mut r = Report::new("t");
        r.page = reportcraft_model::PageSetup {
            fit_to_content: true,
            margin_mm: 10.0,
            ..reportcraft_model::PageSetup::paper(reportcraft_model::Paper::A4, reportcraft_model::Orientation::Landscape)
        };
        r.page_header = band(10.0, Content::Text { text: "Sales".into() });
        r.detail = band(20.0, Content::Field { field: "amount".into() });
        // Page breaks of every kind are ignored: one page.
        r.detail.page_break_after_if = Some("TRUE".into());
        r.detail.rows_per_page = Some(1);
        r.report_footer = band(15.0, Content::Text { text: "End".into() });
        r.report_footer.page_break_before_if = Some("TRUE".into());
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: true,
            header: Band::default(),
            footer: Band::default(),
            restart_page_numbers: false,
            min_rows: None,
        });
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(doc.pages.len(), 1);
        assert_eq!(doc.width_mm, 70.0, "as wide as its elements (50 mm) with the margins, not the paper");
        // Margin, header, three rows, report footer, margin.
        assert!((doc.height_mm - (10.0 + 10.0 + 60.0 + 15.0 + 10.0)).abs() < 1e-9, "{}", doc.height_mm);
        assert_eq!(texts(&doc), ["Sales", "10", "2.5", "5", "End"]);

        // The page footer goes right below the last band.
        r.page_footer = band(5.0, Content::PageNumber);
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(doc.pages.len(), 1);
        assert!((doc.height_mm - 110.0).abs() < 1e-9, "{}", doc.height_mm);
        let footer = doc.pages.iter().flat_map(|p| &p.items).last().unwrap();
        assert!((footer.y_mm - 95.0).abs() < 1e-9, "{}", footer.y_mm);
        assert!(footer.text.starts_with('1'), "{}", footer.text);
        assert!(doc.warnings.is_empty());

        // An element past the paper's right edge widens the page, and is no mistake there.
        r.report_footer.elements.push(Element { x_mm: 300.0, width_mm: 40.0, ..el(Content::Text { text: "Far".into() }) });
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(doc.width_mm, 360.0);
        let far = doc.pages.iter().flat_map(|p| &p.items).find(|i| i.text == "Far").unwrap();
        assert!((far.x_mm - 310.0).abs() < 1e-9 && far.x_mm + far.width_mm <= doc.width_mm - 10.0 + 1e-9, "{far:?}");
        assert!(!r.check(None).iter().any(|d| d.message.contains("right margin")), "{:?}", r.check(None));
        r.page.fit_to_content = false;
        assert!(r.check(None).iter().any(|d| d.message.contains("past the right margin")));
        r.page.fit_to_content = true;
        r.report_footer.elements.pop();

        // Taller than 5 m: cut into pages of 5 m.
        let many = RowSet { rows: (0..300).map(|i| vec![Value::Text("Lyon".into()), Value::Number(f64::from(i))]).collect(), ..rows() };
        let doc = layout(&r, &many, &Params::new()).unwrap();
        assert_eq!(doc.pages.len(), 2);
        assert_eq!(doc.height_mm, FITTED_PAGE_MAX_MM);
        assert_eq!(doc.warnings.len(), 1);
    }

    #[test]
    fn groups_number_their_own_pages() {
        let band = |h: f64, content: Content| Band { height_mm: h, elements: vec![el(content)], ..Band::default() };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        r.page_footer = band(5.0, Content::PageNumber);
        r.detail = band(20.0, Content::Field { field: "amount".into() });
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: true,
            header: Band::default(),
            footer: Band::default(),
            restart_page_numbers: true,
            min_rows: None,
        });
        let numbers = |r: &Report| -> Vec<String> {
            let doc = layout(r, &rows(), &Params::new()).unwrap();
            doc.pages.iter().filter_map(|p| p.items.iter().find(|i| i.text.contains(" / ")).map(|i| i.text.clone())).collect()
        };
        // Lyon's rows on two pages, Paris's on one: each counts its own.
        assert_eq!(numbers(&r), ["1 / 2", "2 / 2", "1 / 1"]);
        r.groups[0].restart_page_numbers = false;
        assert_eq!(numbers(&r), ["1 / 3", "2 / 3", "3 / 3"]);
    }

    #[test]
    fn a_detail_row_kept_with_the_next_band_takes_the_group_footer_along() {
        let field = |f: &str| Content::Field { field: f.into() };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        // 40 mm of body: two 15 mm rows, then 10 mm left for Lyon's 12 mm footer.
        r.detail = Band { height_mm: 15.0, elements: vec![el(field("amount"))], ..Band::default() };
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band::default(),
            footer: Band { height_mm: 12.0, elements: vec![el(Content::Text { text: "end".into() })], ..Band::default() },
            restart_page_numbers: false,
            min_rows: None,
        });
        let pages = |r: &Report| -> Vec<Vec<String>> {
            layout(r, &rows(), &Params::new()).unwrap().pages.iter().map(|p| p.items.iter().map(|i| i.text.clone()).collect()).collect()
        };
        assert_eq!(pages(&r), [vec!["10", "2.5"], vec!["end", "5", "end"]], "the footer alone at the top of page two");
        r.detail.keep_with_next = true;
        assert_eq!(pages(&r), [vec!["10"], vec!["2.5", "end"], vec!["5", "end"]], "each group's last row goes along with its footer");
        // The report footer follows the last row too.
        r.groups.clear();
        r.report_footer = Band { height_mm: 12.0, elements: vec![el(Content::Text { text: "all".into() })], ..Band::default() };
        assert_eq!(pages(&r), [vec!["10", "5"], vec!["2.5", "all"]]);
    }

    #[test]
    fn rows_kept_together_are_measured_as_they_will_show() {
        let col = |n: &str| Column { name: n.into(), field_type: FieldType::Text };
        let data = |note: &str| RowSet {
            columns: vec![col("g"), col("v"), col("note")],
            rows: (1..=3).map(|i| vec![Value::Text("A".into()), Value::Text(format!("a{i}")), Value::Text(note.into())]).collect(),
        };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        // 40 mm of body: a 15 mm title leaves 25 mm, room for the header and three 5 mm rows as
        // designed, but not when each row's note wraps.
        r.report_header = Band { height_mm: 15.0, elements: vec![el(Content::Text { text: "R".into() })], ..Band::default() };
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![
                el(Content::Field { field: "v".into() }),
                Element { x_mm: 30.0, width_mm: 30.0, can_grow: true, ..el(Content::Field { field: "note".into() }) },
            ],
            ..Band::default()
        };
        r.groups.push(Group {
            field: "g".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            restart_page_numbers: false,
            min_rows: Some(3),
            header: Band { height_mm: 5.0, elements: vec![el(Content::Field { field: "g".into() })], ..Band::default() },
            footer: Band::default(),
        });
        let header_page = |d: &RowSet| layout(&r, d, &Params::new()).unwrap().pages.iter().position(|p| p.items.iter().any(|i| i.text == "A"));
        assert_eq!(header_page(&data("short")), Some(0), "as designed, it fits");
        let note = "a note that wraps on two lines";
        assert!(measure::wrap(note, 30.0, 10.0, false, 10).len() == 2);
        assert_eq!(header_page(&data(note)), Some(1), "grown, the header takes its three rows to the next page");
    }

    #[test]
    fn inner_group_bands_between_kept_rows_are_measured_as_they_will_show() {
        let col = |n: &str| Column { name: n.into(), field_type: FieldType::Text };
        let data = RowSet {
            columns: vec![col("region"), col("branch"), col("v"), col("note")],
            rows: [("A", "a1"), ("A", "a2"), ("B", "b1"), ("B", "b2")]
                .into_iter()
                .map(|(b, v)| vec![Value::Text("North".into()), Value::Text(b.into()), Value::Text(v.into()), Value::Text(String::new())])
                .collect(),
        };
        let field = |f: &str| Content::Field { field: f.into() };
        let group = |f: &str, min_rows, footer: Band| Group {
            field: f.into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            restart_page_numbers: false,
            min_rows,
            header: Band { height_mm: 5.0, elements: vec![el(field(f))], ..Band::default() },
            footer,
        };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        // 40 mm of body, a 5 mm title. The region's header keeps its four rows along: 35 mm as
        // they show, 40 mm as designed (the branch footer between them is blank, so hidden).
        r.report_header = Band { height_mm: 5.0, elements: vec![el(Content::Text { text: "R".into() })], ..Band::default() };
        r.detail = Band { height_mm: 5.0, elements: vec![el(field("v"))], ..Band::default() };
        let blank_footer = Band { height_mm: 5.0, elements: vec![el(field("note"))], hide_when_blank: true, ..Band::default() };
        r.groups = vec![group("region", Some(4), Band::default()), group("branch", None, blank_footer)];
        let doc = layout(&r, &data, &Params::new()).unwrap();
        let texts: Vec<Vec<&str>> = doc.pages.iter().map(|p| p.items.iter().map(|i| i.text.as_str()).collect()).collect();
        assert_eq!(texts, [vec!["R", "North", "A", "a1", "a2", "B", "b1", "b2"]]);
    }

    #[test]
    fn groups_keep_their_first_and_last_rows_together() {
        let field = |f: &str| Content::Field { field: f.into() };
        let col = |n: &str| Column { name: n.into(), field_type: FieldType::Text };
        let data = |groups: &[(&str, usize)]| RowSet {
            columns: vec![col("g"), col("v")],
            rows: groups
                .iter()
                .flat_map(|&(g, n)| (1..=n).map(move |i| vec![Value::Text(g.into()), Value::Text(format!("{}{i}", g.to_lowercase()))]))
                .collect(),
        };
        // 40 mm of body, 10 mm bands.
        let report = |header: f64, min_rows: Option<u32>| {
            let mut r = Report::new("t");
            r.page.height_mm = 60.0;
            r.page.margin_mm = 10.0;
            if header > 0.0 {
                r.report_header = Band { height_mm: header, elements: vec![el(Content::Text { text: "R".into() })], ..Band::default() };
            }
            r.detail = Band { height_mm: 10.0, elements: vec![el(field("v"))], ..Band::default() };
            r.groups.push(Group {
                field: "g".into(),
                keep_together: false,
                repeat_header: false,
                page_break_before: false,
                restart_page_numbers: false,
                min_rows,
                header: Band { height_mm: 10.0, elements: vec![el(field("g"))], ..Band::default() },
                footer: Band::default(),
            });
            r
        };
        let pages = |r: &Report, d: &RowSet| -> Vec<Vec<String>> {
            layout(r, d, &Params::new()).unwrap().pages.iter().map(|p| p.items.iter().map(|i| i.text.clone()).collect()).collect()
        };
        // Orphans: a header and one row at the bottom of a page.
        let three = data(&[("A", 3)]);
        assert_eq!(pages(&report(20.0, None), &three), [vec!["R", "A", "a1"], vec!["a2", "a3"]]);
        assert_eq!(pages(&report(20.0, Some(2)), &three), [vec!["R"], vec!["A", "a1", "a2", "a3"]], "the header takes two rows along");
        // A group with fewer rows than asked keeps them all; a request no page holds is left out.
        assert_eq!(pages(&report(10.0, Some(5)), &three), [vec!["R"], vec!["A", "a1", "a2", "a3"]]);
        let six = data(&[("A", 6)]);
        assert_eq!(pages(&report(10.0, Some(10)), &six), pages(&report(10.0, None), &six), "six rows and a header never fit on a page");
        // Widows: one row alone at the top of a page.
        let four = data(&[("A", 4), ("B", 1)]);
        assert_eq!(pages(&report(0.0, None), &four), [vec!["A", "a1", "a2", "a3"], vec!["a4", "B", "b1"]]);
        assert_eq!(pages(&report(0.0, Some(2)), &four), [vec!["A", "a1", "a2"], vec!["a3", "a4", "B", "b1"]], "two rows end the group");
        // Without a header, the first rows keep together by themselves.
        let mut r = report(30.0, Some(2));
        r.groups[0].header = Band::default();
        assert_eq!(pages(&r, &three), [vec!["R"], vec!["a1", "a2", "a3"]]);
        r.groups[0].min_rows = None;
        assert_eq!(pages(&r, &three), [vec!["R", "a1"], vec!["a2", "a3"]]);
    }

    #[test]
    fn a_subreport_repeats_its_titles_on_the_pages_it_continues_on() {
        let mut child = Report::new("lines");
        child.report_header = Band { height_mm: 5.0, elements: vec![el(Content::Text { text: "Amount".into() })], ..Band::default() };
        child.detail = Band { height_mm: 5.0, elements: vec![el(Content::Field { field: "amount".into() })], ..Band::default() };
        child.report_footer = Band { height_mm: 5.0, elements: vec![el(Content::Text { text: "end".into() })], ..Band::default() };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        // 40 mm of body: a 23 mm title, then the titles and two lines; then the titles and seven
        // lines a page (5 mm each).
        r.report_header = Band { height_mm: 23.0, elements: vec![el(Content::Text { text: "title".into() })], ..Band::default() };
        let sub = |repeat_header| Content::Subreport {
            report: Box::new(child.clone()),
            dataset: "lines".into(),
            links: vec![],
            hide_when_empty: true,
            repeat_header,
            results: Vec::new(),
        };
        r.report_footer = Band { height_mm: 5.0, elements: vec![el(sub(true))], ..Band::default() };
        let col = |n: &str| Column { name: n.into(), field_type: FieldType::Number };
        let lines = RowSet { columns: vec![col("amount")], rows: (1..=12).map(|i| vec![Value::Int(i)]).collect() };
        let datasets = Datasets::from([("lines".to_owned(), Arc::new(lines))]);
        let pages = |r: &Report| -> Vec<Vec<String>> {
            let doc = render(r, &RowSet { columns: rows().columns, rows: vec![] }, &datasets, &Params::new(), &Cancel::default()).unwrap();
            doc.pages.iter().map(|p| p.items.iter().map(|i| i.text.clone()).collect()).collect()
        };
        let s = |v: &[&str]| v.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
        let expected =
            [s(&["title", "Amount", "1", "2"]), s(&["Amount", "3", "4", "5", "6", "7", "8", "9"]), s(&["Amount", "10", "11", "12", "end"])];
        assert_eq!(pages(&r), expected);
        // Titles placed are where they sit: on the second page they come at the top.
        let doc = render(&r, &RowSet { columns: rows().columns, rows: vec![] }, &datasets, &Params::new(), &Cancel::default()).unwrap();
        let top = doc.pages[1].items.first().map(|i| i.y_mm);
        assert_eq!(top, Some(r.page.margin_mm));
        // Without the option, once.
        r.report_footer.elements[0].content = sub(false);
        assert_eq!(pages(&r).iter().flatten().filter(|t| *t == "Amount").count(), 1);
        // Titles that move to the next page with the first line are not printed twice there.
        r.report_header.height_mm = 33.0;
        if let Some(Element { content: Content::Subreport { report, repeat_header, .. }, .. }) = r.report_footer.elements.first_mut() {
            report.report_header.keep_with_next = true;
            *repeat_header = true;
        }
        assert_eq!(pages(&r)[1].iter().filter(|t| *t == "Amount").count(), 1, "{:?}", pages(&r));
    }

    #[test]
    fn a_subreport_header_kept_with_the_next_band_never_ends_a_page() {
        let field = |f: &str| Content::Field { field: f.into() };
        let mut child = Report::new("lines");
        child.report_header = Band { height_mm: 5.0, elements: vec![el(Content::Text { text: "Amount".into() })], ..Band::default() };
        child.detail = Band { height_mm: 5.0, elements: vec![el(field("amount"))], ..Band::default() };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        // 40 mm of body: a 33 mm title, then the subreport's 5 mm header fits but not its first line.
        r.report_header = Band { height_mm: 33.0, elements: vec![el(Content::Text { text: "title".into() })], ..Band::default() };
        r.report_footer = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Subreport {
                report: Box::new(child),
                dataset: "lines".into(),
                links: vec![],
                hide_when_empty: true,
                repeat_header: false,
                results: Vec::new(),
            })],
            ..Band::default()
        };
        let datasets = Datasets::from([("lines".to_owned(), Arc::new(rows()))]);
        let pages = |r: &Report| -> Vec<Vec<String>> {
            render(r, &RowSet { columns: rows().columns, rows: vec![] }, &datasets, &Params::new(), &Cancel::default())
                .unwrap()
                .pages
                .iter()
                .map(|p| p.items.iter().map(|i| i.text.clone()).collect())
                .collect()
        };
        assert_eq!(pages(&r), [vec!["title", "Amount"], vec!["10", "5", "2.5"]]);
        if let Content::Subreport { report: child, .. } = &mut r.report_footer.elements[0].content {
            child.report_header.keep_with_next = true;
        }
        assert_eq!(pages(&r), [vec!["title"], vec!["Amount", "10", "5", "2.5"]]);
    }

    #[test]
    fn blank_rows_fill_a_form_up_to_its_rows_per_page() {
        // A ruled row: a box with the amount in it.
        let ruled = |r: &mut Report, rows_per_page: u32| {
            r.detail = Band {
                height_mm: 5.0,
                rows_per_page: Some(rows_per_page),
                fill_rows: true,
                elements: vec![
                    el(Content::Rect { border_mm: 0.2, border_color: "#000000".into(), fill: None }),
                    el(Content::Field { field: "amount".into() }),
                ],
                ..Band::default()
            };
        };
        // Per page: (top of each box, texts).
        let pages = |r: &Report| -> Vec<(Vec<f64>, Vec<String>)> {
            let doc = layout(r, &rows(), &Params::new()).unwrap();
            doc.pages
                .iter()
                .map(|p| {
                    let boxes = p.items.iter().filter(|i| matches!(i.shape, Some(Shape::Rect { .. }))).map(|i| i.y_mm).collect();
                    (boxes, p.items.iter().filter(|i| !i.text.is_empty()).map(|i| i.text.clone()).collect())
                })
                .collect()
        };
        let mut r = Report::new("t");
        r.page.height_mm = 100.0;
        r.page.margin_mm = 10.0;
        // A form per branch: Lyon's two rows and Paris' one, each page filled to four rows, the
        // footer below them.
        ruled(&mut r, 4);
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: true,
            header: Band::default(),
            footer: Band { height_mm: 5.0, elements: vec![el(Content::Text { text: "end".into() })], ..Band::default() },
            restart_page_numbers: false,
            min_rows: None,
        });
        let rows4 = vec![10.0, 15.0, 20.0, 25.0];
        let own = |t: &[&str]| t.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(pages(&r), [(rows4.clone(), own(&["10", "2.5", "end"])), (rows4.clone(), own(&["5", "end"]))]);
        let footer_y = |r: &Report| layout(r, &rows(), &Params::new()).unwrap().pages[0].items.iter().find(|i| i.text == "end").map(|i| i.y_mm);
        assert_eq!(footer_y(&r), Some(30.0), "below the four rows");
        // A page full of rows sends the next group over whole: its header doesn't stay behind.
        let mut plain = r.clone();
        ruled(&mut plain, 2);
        plain.detail.fill_rows = false;
        plain.groups[0].page_break_before = false;
        plain.groups[0].header = Band { height_mm: 5.0, elements: vec![el(Content::Field { field: "branch".into() })], ..Band::default() };
        let texts: Vec<Vec<String>> = pages(&plain).into_iter().map(|(_, t)| t).collect();
        assert_eq!(texts, [own(&["Lyon", "10", "2.5", "end"]), own(&["Paris", "5", "end"])]);
        // Without groups: the last page only; a full page isn't filled further.
        r.groups.clear();
        ruled(&mut r, 2);
        assert_eq!(pages(&r), [(vec![10.0, 15.0], own(&["10", "5"])), (vec![10.0, 15.0], own(&["2.5"]))]);
        // Never past the page footer: 16 rows of body at most, whatever the count asks.
        ruled(&mut r, 50);
        let all = pages(&r);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0.len(), 16, "80 mm of body, 5 mm rows");
        // Off, as before.
        r.detail.fill_rows = false;
        assert_eq!(pages(&r)[0].0.len(), 3);
    }

    #[test]
    fn subreports_hand_their_totals_to_the_parent() {
        use reportcraft_model::{FormulaField, SubreportLink, SubreportResult};
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let text = |t: &str| Value::Text(t.into());
        let invoices = RowSet {
            columns: vec![col("id", FieldType::Text), col("total", FieldType::Number)],
            rows: vec![
                vec![text("A"), Value::Number(100.0)],
                vec![text("B"), Value::Number(50.0)],
                vec![text("C"), Value::Number(30.0)],
                vec![Value::Null, Value::Number(10.0)],
            ],
        };
        let payments = RowSet {
            columns: vec![col("invoice", FieldType::Text), col("amount", FieldType::Number)],
            rows: vec![
                vec![text("A"), Value::Number(40.0)],
                vec![text("B"), Value::Number(20.0)],
                vec![text("A"), Value::Number(60.0)],
                vec![Value::Null, Value::Number(5.0)],
            ],
        };
        let datasets = Datasets::from([("payments".to_owned(), Arc::new(payments))]);
        let mut child = Report::new("payments");
        child.formulas.push(FormulaField { name: "half".into(), expression: "[amount] / 2".into() });
        child.detail = Band { height_mm: 5.0, elements: vec![el(Content::Field { field: "amount".into() })], ..Band::default() };
        let result = |name: &str, function, field: &str| SubreportResult { name: name.into(), function, field: field.into() };
        let sub = Content::Subreport {
            report: Box::new(child),
            dataset: "payments".into(),
            links: vec![SubreportLink { parent: "id".into(), child: "invoice".into() }],
            hide_when_empty: true,
            repeat_header: false,
            results: vec![
                result("paid", AggregateFn::Sum, "amount"),
                result("count", AggregateFn::Count, "amount"),
                result("best", AggregateFn::Max, "amount"),
                result("halves", AggregateFn::Sum, "half"),
            ],
        };
        let mut r = Report::new("t");
        r.formulas.push(FormulaField { name: "due".into(), expression: "[total] - [paid]".into() });
        r.detail = Band { height_mm: 10.0, elements: vec![Element { height_mm: 5.0, ..el(sub) }], ..Band::default() };
        r.report_footer = Band {
            height_mm: 5.0,
            elements: vec![
                el(Content::Aggregate { function: AggregateFn::Sum, field: "due".into() }),
                Element { x_mm: 50.0, ..el(Content::Aggregate { function: AggregateFn::Sum, field: "paid".into() }) },
            ],
            ..Band::default()
        };
        let out = results::prepared(&r, &invoices, &datasets, &Params::new(), &Cancel::default()).unwrap().unwrap();
        let names: Vec<&str> = out.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["id", "total", "paid", "count", "best", "halves", "due"]);
        let tail: Vec<&[Value]> = out.rows.iter().map(|row| &row[2..]).collect();
        let (n, i) = (Value::Number, Value::Int);
        // A: two payments; B: one; C: none (a sum and a count of 0, no maximum); no id: links to
        // nothing, not to the payment without an invoice.
        assert_eq!(
            tail,
            [
                &[n(100.0), i(2), n(60.0), n(50.0), n(0.0)][..],
                &[n(20.0), i(1), n(20.0), n(10.0), n(30.0)],
                &[i(0), i(0), Value::Null, i(0), n(30.0)],
                &[i(0), i(0), Value::Null, i(0), n(10.0)],
            ]
        );
        let doc = render(&r, &invoices, &datasets, &Params::new(), &Cancel::default()).unwrap();
        let shown = texts(&doc);
        assert_eq!(&shown[shown.len() - 2..], ["70", "120"], "the parent totals its subreports' results: {shown:?}");
        // Without the dataset there is nothing to total.
        assert!(matches!(render(&r, &invoices, &Datasets::new(), &Params::new(), &Cancel::default()), Err(Error::NotFound(_))));
    }

    #[test]
    fn what_lies_below_a_subreport_follows_its_end() {
        let field = |f: &str| Content::Field { field: f.into() };
        let mut child = Report::new("payments");
        child.detail = Band { height_mm: 5.0, elements: vec![el(field("amount"))], ..Band::default() };
        let sub = Content::Subreport {
            report: Box::new(child),
            dataset: "payments".into(),
            links: vec![reportcraft_model::SubreportLink { parent: "branch".into(), child: "branch".into() }],
            hide_when_empty: true,
            repeat_header: false,
            results: Vec::new(),
        };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        // 40 mm of body: a 2 mm title, the payments, a total 1 mm below them, beside a note.
        r.detail = Band {
            height_mm: 10.0,
            elements: vec![
                Element { height_mm: 2.0, ..el(field("branch")) },
                Element { x_mm: 0.0, y_mm: 2.0, height_mm: 2.0, ..el(sub) },
                Element { x_mm: 60.0, y_mm: 2.0, height_mm: 2.0, ..el(Content::Text { text: "beside".into() }) },
                Element { y_mm: 5.0, height_mm: 5.0, ..el(Content::Text { text: "total".into() }) },
            ],
            ..Band::default()
        };
        let mut datasets = Datasets::new();
        let pay = |b: &str, a: f64| vec![Value::Text(b.into()), Value::Number(a)];
        let payments =
            RowSet { columns: rows().columns, rows: vec![pay("Lyon", 1.0), pay("Lyon", 2.0), pay("Lyon", 3.0), pay("Lyon", 3.5), pay("Paris", 9.0)] };
        datasets.insert("payments".into(), Arc::new(payments));
        let doc = render(&r, &rows(), &datasets, &Params::new(), &Cancel::default()).unwrap();
        let pages: Vec<Vec<(String, f64)>> = doc.pages.iter().map(|p| p.items.iter().map(|i| (i.text.clone(), i.y_mm)).collect()).collect();
        let lyon = |top: f64| {
            let mut v = vec![("Lyon", top), ("beside", top + 2.0)];
            v.extend([("1", 2.0), ("2", 7.0), ("3", 12.0), ("3.5", 17.0)].map(|(t, y)| (t, top + y)));
            v.push(("total", top + 23.0));
            v
        };
        let own = |v: Vec<(&str, f64)>| v.into_iter().map(|(t, y)| (t.to_owned(), y)).collect::<Vec<_>>();
        // Rows in data order: Lyon, Paris, Lyon (both Lyon rows link to Lyon's payments).
        // Lyon: the total 1 mm below the payments (12–32); "beside" stays where the band put it.
        // Paris at 38: its payment ends at 45 and the total no longer fits (45 + 6 > 50): next page.
        let mut first = lyon(10.0);
        first.extend([("Paris", 38.0), ("beside", 40.0), ("9", 40.0)]);
        assert_eq!(pages[0], own(first));
        let mut second = vec![("total", 11.0)];
        second.extend(lyon(16.0));
        assert_eq!(pages[1], own(second));
        // A subreport with no rows: what lies below stays where the band put it.
        let mut none = render(
            &r,
            &rows(),
            &Datasets::from([("payments".to_owned(), Arc::new(RowSet { columns: rows().columns, rows: vec![] }))]),
            &Params::new(),
            &Cancel::default(),
        )
        .unwrap()
        .pages;
        let first = none.remove(0);
        assert_eq!(first.items.iter().find(|i| i.text == "total").map(|i| i.y_mm), Some(15.0));
    }

    #[test]
    fn a_group_kept_together_is_measured_as_it_will_show() {
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        // Lyon: 4 rows; Paris: 4 rows, two of them hidden by the detail's condition.
        let data = RowSet {
            columns: vec![col("branch", FieldType::Text), col("amount", FieldType::Number), col("note", FieldType::Text)],
            rows: [("Lyon", 1.0), ("Lyon", 2.0), ("Lyon", 3.0), ("Lyon", 4.0), ("Paris", 5.0), ("Paris", 0.0), ("Paris", 0.0), ("Paris", 8.0)]
                .into_iter()
                .map(|(b, a)| vec![Value::Text(b.into()), Value::Number(a), Value::Text(String::new())])
                .collect(),
        };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: true,
            repeat_header: false,
            page_break_before: false,
            restart_page_numbers: false,
            min_rows: None,
            header: Band { height_mm: 5.0, elements: vec![el(Content::Field { field: "branch".into() })], ..Band::default() },
            footer: Band { height_mm: 5.0, elements: vec![el(Content::Field { field: "note".into() })], hide_when_blank: true, ..Band::default() },
        });
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Field { field: "amount".into() })],
            visible_if: Some("[amount] > 0".into()),
            ..Band::default()
        };
        let pages = |r: &Report| -> Vec<Vec<String>> {
            layout(r, &data, &Params::new()).unwrap().pages.iter().map(|p| p.items.iter().map(|i| i.text.clone()).collect()).collect()
        };
        // 40 mm of body. Lyon takes 25 mm (its footer is blank, so hidden). Paris as designed
        // would take 30 mm and move to page two; as it shows (header and two rows) it takes 15.
        assert_eq!(pages(&r), [["Lyon", "1", "2", "3", "4", "Paris", "5", "8"]]);
        // Text that grows makes a group taller than designed. Without the footer and the hidden
        // rows, Paris as designed takes 15 mm, just the room left; its notes wrap, so it moves on
        // whole (less than a page).
        r.groups[0].footer = Band::default();
        let mut grown = data.clone();
        grown.rows.retain(|row| row[1] != Value::Number(0.0));
        for row in grown.rows.iter_mut().skip(4) {
            row[2] = Value::Text("a note that wraps on two lines".into());
        }
        r.detail.elements.push(Element { x_mm: 30.0, width_mm: 30.0, can_grow: true, ..el(Content::Field { field: "note".into() }) });
        let doc = layout(&r, &grown, &Params::new()).unwrap();
        let paris_page = doc.pages.iter().position(|p| p.items.iter().any(|i| i.text == "Paris"));
        let lines = measure::wrap("a note that wraps on two lines", 30.0, 10.0, false, 10).len();
        assert!(lines >= 2 && 5.0 + 2.0 * lines as f64 * measure::line_mm(10.0) <= 40.0, "{lines} lines");
        assert_eq!(paris_page, Some(1), "Paris moves to page two as a whole");
    }

    #[test]
    fn group_options_never_make_blank_pages_or_loop() {
        let many = RowSet {
            columns: rows().columns,
            rows: (0..40).map(|i| vec![Value::Text(if i < 30 { "Lyon" } else { "Paris" }.into()), Value::Number(1.0)]).collect(),
        };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 5.0;
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: true,
            repeat_header: true,
            page_break_before: true,
            header: Band {
                height_mm: 6.0,
                elements: vec![el(Content::Field { field: "branch".into() })],
                page_break_before_if: None,
                visible_if: None,
                keep_with_next: false,
                can_shrink: false,
                page_break_after_if: None,
                rows_per_page: None,
                hide_on_first_page: false,
                hide_when_blank: false,
                fill_rows: false,
            },
            footer: Band::default(),
            restart_page_numbers: false,
            min_rows: None,
        });
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Field { field: "amount".into() })],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let doc = layout(&r, &many, &Params::new()).unwrap();
        // Body 50 mm: Lyon (6 + 30 x 5 = 156 mm) can't be kept together, so it flows from page one,
        // repeating its header (8 rows per page after it); Paris starts a new page.
        assert!(doc.pages.iter().all(|p| !p.items.is_empty()), "no blank page");
        let first_texts: Vec<&str> = doc.pages.iter().filter_map(|p| p.items.first().map(|i| i.text.as_str())).collect();
        assert_eq!(first_texts, ["Lyon", "Lyon", "Lyon", "Lyon", "Paris", "Paris"]);
    }

    #[test]
    fn refresh_and_print_times_follow_the_locale() {
        let mut report = Report::new("r");
        report.locale = "fr".into();
        report.report_header = Band {
            height_mm: 6.0,
            elements: vec![el(Content::RefreshedAt), el(Content::PrintedAt)],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let mut params = Params::new();
        params.insert(REFRESHED_AT.into(), "2026-10-01T14:05:09+02:00".into());
        let doc = layout(&report, &rows(), &params).unwrap();
        let t = texts(&doc);
        assert!(t.contains(&"01/10/2026 14:05".to_owned()), "{t:?}");
        assert!(!t.iter().any(|x| x.contains("2026-")), "no printing time given: nothing shown");
    }

    #[test]
    fn a_cancelled_render_stops() {
        let report = Report::new("r");
        let cancel = Cancel::default();
        assert!(layout_with_cancel(&report, &rows(), &Params::new(), &cancel).is_ok());
        cancel.cancel();
        assert!(matches!(layout_with_cancel(&report, &rows(), &Params::new(), &cancel), Err(Error::Cancelled(_))));
        let late = Cancel::default().with_time_limit(std::time::Duration::ZERO);
        assert!(matches!(layout_with_cancel(&report, &rows(), &Params::new(), &late), Err(Error::TooLarge(_))));
    }

    #[test]
    fn running_totals_add_up_each_group_to_the_current_row() {
        let f = |e: &str| el(Content::Formula { expression: e.into() });
        let band = |elements: Vec<Element>| Band { height_mm: 6.0, elements, ..Band::default() };
        let mut r = Report::new("t");
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: band(vec![f("[branch] & \" from \" & RUNNINGSUM([amount])")]),
            footer: band(vec![f("\"total \" & RUNNINGSUM([amount]) & \" in \" & RUNNINGCOUNT([amount])")]),
            restart_page_numbers: false,
            min_rows: None,
        });
        r.detail = band(vec![f("RUNNINGCOUNT([branch]) & \": \" & [amount] & \" → \" & RUNNINGSUM([amount])")]);
        r.page_footer = band(vec![f("\"page \" & RUNNINGSUM([amount]) & \".\"")]);
        r.report_footer = band(vec![f("\"all \" & RUNNINGSUM([amount])")]);
        let doc = layout(&r, &rows(), &Params::new()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            texts(&doc),
            ["Lyon from 10", "1: 10 → 10", "2: 2.5 → 12.5", "total 12.5 in 2", "Paris from 5", "1: 5 → 5", "total 5 in 1", "all 17.5", "page 17.5."],
            "header: the first row's; footer: the group's total; a page footer runs over its page's rows"
        );
    }

    #[test]
    fn running_totals_run_over_an_outer_group_or_the_whole_report() {
        let f = |e: &str| el(Content::Formula { expression: e.into() });
        let band = |elements: Vec<Element>| Band { height_mm: 6.0, elements, ..Band::default() };
        let group = |field: &str, footer: Vec<Element>| Group {
            field: field.into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band::default(),
            footer: band(footer),
            restart_page_numbers: false,
            min_rows: None,
        };
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let row = |region: &str, branch: &str, amount: f64| vec![Value::Text(region.into()), Value::Text(branch.into()), Value::Number(amount)];
        let rows = RowSet {
            columns: vec![col("region", FieldType::Text), col("branch", FieldType::Text), col("amount", FieldType::Number)],
            rows: vec![row("South", "Nice", 4.0), row("North", "Lille", 1.0), row("North", "Amiens", 2.0), row("North", "Lille", 3.0)],
        };
        let mut r = Report::new("t");
        r.groups.push(group("region", vec![f("\"region \" & RUNNINGSUM([amount], [region]) & \" of \" & RUNNINGSUM([amount], \"report\")")]));
        r.groups.push(group("branch", vec![]));
        r.detail = band(vec![f(
            "[branch] & \" \" & RUNNINGSUM([amount]) & \"/\" & RUNNINGSUM([amount], [region]) & \"/\" & RUNNINGCOUNT([amount], \"report\")",
        )]);
        r.page_footer = band(vec![f("\"carried \" & RUNNINGSUM([amount], \"report\")")]);
        let doc = layout(&r, &rows, &Params::new()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            texts(&doc),
            ["Amiens 2/2/1", "Lille 1/3/2", "Lille 4/6/3", "region 6 of 6", "Nice 4/4/4", "region 4 of 10", "carried 10"],
            "the branch, the region and the whole report each run on; a page footer reads the page's last row"
        );
    }

    #[test]
    fn page_footers_total_the_rows_of_their_page() {
        let f = |e: &str| el(Content::Formula { expression: e.into() });
        let band = |h: f64, elements: Vec<Element>| Band { height_mm: h, elements, ..Band::default() };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        // 60 - 2 * 10 - 5 - 5 = 30 mm of body: two 12 mm rows per page.
        r.page_header = band(5.0, vec![f("\"brought \" & (RUNNINGSUM([amount], \"report\") - [amount])")]);
        r.detail = band(12.0, vec![el(Content::Field { field: "amount".into() })]);
        r.page_footer =
            band(5.0, vec![f("\"page \" & SUM([amount]) & \" in \" & COUNT([amount]) & \", carried \" & RUNNINGSUM([amount], \"report\")")]);
        r.report_footer = band(5.0, vec![el(Content::Aggregate { function: AggregateFn::Sum, field: "amount".into() })]);
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        let pages: Vec<Vec<String>> = doc.pages.iter().map(|p| p.items.iter().map(|i| i.text.clone()).collect()).collect();
        assert_eq!(
            pages,
            [vec!["brought 0", "10", "5", "page 15 in 2, carried 15"], vec!["brought 15", "2.5", "17.5", "page 2.5 in 1, carried 17.5"],],
            "the report footer's total isn't a detail row of its page"
        );
    }

    #[test]
    fn formulas_read_the_page_number_and_the_page_count() {
        let f = |e: &str| el(Content::Formula { expression: e.into() });
        let band = |h: f64, elements: Vec<Element>| Band { height_mm: h, elements, ..Band::default() };
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.margin_mm = 10.0;
        // 60 - 2 * 10 - 5 = 35 mm of body: one 20 mm row per page.
        r.detail = band(20.0, vec![el(Content::Field { field: "amount".into() })]);
        r.page_footer = band(5.0, vec![f("\"Page \" & PAGENUMBER() & \" of \" & TOTALPAGES()")]);
        let mut last = f("\"last page\"");
        last.visible_if = Some("PAGENUMBER() = TOTALPAGES()".into());
        r.page_footer.elements.push(last);
        let pages = |doc: &Document| -> Vec<Vec<String>> { doc.pages.iter().map(|p| p.items.iter().map(|i| i.text.clone()).collect()).collect() };
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(pages(&doc), [vec!["10", "Page 1 of 3"], vec!["5", "Page 2 of 3"], vec!["2.5", "Page 3 of 3", "last page"]]);
        // A group numbering its own pages: each branch counts from 1.
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: true,
            header: Band::default(),
            footer: Band::default(),
            restart_page_numbers: true,
            min_rows: None,
        });
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(pages(&doc), [vec!["10", "Page 1 of 2"], vec!["2.5", "Page 2 of 2", "last page"], vec!["5", "Page 1 of 1", "last page"]]);
        // Without TOTALPAGES, one layout; a spreadsheet is one page.
        r.page_footer.elements.clear();
        r.detail.elements.push(f("PAGENUMBER() & \"/\" & TOTALPAGES()"));
        let doc = render_continuous(&r, &rows(), &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
        assert!(texts(&doc).iter().filter(|t| t.contains('/')).all(|t| t == "1/1"), "{:?}", texts(&doc));
    }

    #[test]
    fn labels_start_after_the_positions_already_used() {
        let mut r = Report::new("t");
        // 3 columns of 60 mm, 10 mm margins: 190 mm wide; labels 20 mm high, 13 rows a column.
        r.page.width_mm = 210.0;
        r.page.height_mm = 280.0;
        r.page.margin_mm = 10.0;
        r.page.columns = 3;
        r.page.column_gap_mm = 5.0;
        r.page.column_order = reportcraft_model::ColumnOrder::Across;
        r.detail = Band { height_mm: 20.0, elements: vec![el(Content::Field { field: "amount".into() })], ..Band::default() };
        let places = |r: &Report, skip: usize| -> Result<Vec<(f64, f64)>> {
            let params: Params = [(SKIP_LABELS.to_owned(), skip.to_string())].into();
            let doc = layout(r, &rows(), &params)?;
            Ok(doc.pages.iter().flat_map(|p| p.items.iter().map(|i| (i.x_mm, i.y_mm))).collect())
        };
        let (left, step) = (10.0, 65.0);
        assert_eq!(places(&r, 0).unwrap(), [(left, 10.0), (left + step, 10.0), (left + 2.0 * step, 10.0)]);
        // Four used: the first label is the second of row two, the next ones follow it.
        assert_eq!(places(&r, 4).unwrap(), [(left + step, 30.0), (left + 2.0 * step, 30.0), (left, 50.0)]);
        // Down the columns: four used fill column one's first four rows.
        r.page.column_order = reportcraft_model::ColumnOrder::Down;
        assert_eq!(places(&r, 4).unwrap(), [(left, 90.0), (left, 110.0), (left, 130.0)]);
        assert_eq!(places(&r, 13).unwrap()[0], (left + step, 10.0), "column one is full");
        // A sheet of 39 positions can't skip 39.
        assert!(places(&r, 39).unwrap_err().to_string().contains("holds 39"));
        // The last free position: column three, row thirteen.
        assert_eq!(places(&r, 38).unwrap()[0], (left + 2.0 * step, 250.0));
    }

    #[test]
    fn barcodes_too_fine_to_print_are_warned_about_once() {
        let code = |width: f64| Element {
            width_mm: width,
            height_mm: 12.0,
            ..el(Content::Barcode {
                symbology: reportcraft_model::Symbology::Code128,
                field: None,
                text: Some("RENTAL-2026-000123456".into()),
                show_text: false,
                ec_level: reportcraft_model::EcLevel::M,
                check: false,
            })
        };
        let mut r = Report::new("t");
        r.detail = Band { height_mm: 14.0, elements: vec![code(30.0)], ..Band::default() };
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(doc.warnings.len(), 1, "three rows, one element: {:?}", doc.warnings);
        assert!(doc.warnings[0].contains("Code128") && doc.warnings[0].contains("0.25 mm"), "{}", doc.warnings[0]);
        r.detail.elements[0] = code(120.0);
        assert!(layout(&r, &rows(), &Params::new()).unwrap().warnings.is_empty(), "0.4 mm modules print");
    }

    #[test]
    fn bands_hide_when_their_data_is_blank() {
        let col = |n: &str| Column { name: n.into(), field_type: FieldType::Text };
        let data = RowSet {
            columns: vec![col("item"), col("note")],
            rows: vec![
                vec![Value::Text("a".into()), Value::Text("fragile".into())],
                vec![Value::Text("b".into()), Value::Null],
                vec![Value::Text("c".into()), Value::Text("  ".into())],
            ],
        };
        let mut r = Report::new("t");
        r.detail = Band {
            height_mm: 10.0,
            elements: vec![
                el(Content::Text { text: "Note:".into() }),
                Element { x_mm: 20.0, ..el(Content::Field { field: "note".into() }) },
                Element { y_mm: 5.0, ..el(Content::Line { thickness_mm: 0.2, color: "#000000".into() }) },
            ],
            hide_when_blank: true,
            ..Band::default()
        };
        let lines = |r: &Report| -> Vec<(String, f64)> {
            let doc = layout(r, &data, &Params::new()).unwrap();
            doc.pages.iter().flat_map(|p| p.items.iter().filter(|i| !i.text.is_empty()).map(|i| (i.text.clone(), i.y_mm))).collect()
        };
        let top = r.page.margin_mm;
        // Only the row with a note shows, with its label; the others take no room.
        assert_eq!(lines(&r), [("Note:".into(), top), ("fragile".into(), top)]);
        r.detail.hide_when_blank = false;
        assert_eq!(lines(&r).len(), 5, "every row shows its label (and the blank-looking note)");
        // A hidden field is blank too; a band with only fixed text always shows.
        r.detail.hide_when_blank = true;
        r.detail.elements[1].visible_if = Some("FALSE".into());
        assert!(lines(&r).is_empty());
        r.detail.elements.remove(1);
        assert_eq!(lines(&r).len(), 3);
    }

    #[test]
    fn charts_cross_tabs_and_subreports_without_rows_are_blank() {
        use reportcraft_model::{AggregateFn, ChartKind, SubreportLink};
        let field = |f: &str| Content::Field { field: f.into() };
        // A detail band with a label and the row's payments: hidden where there are none.
        let mut child = Report::new("payments");
        child.report_header = Band { height_mm: 4.0, elements: vec![el(Content::Text { text: "Paid".into() })], ..Band::default() };
        child.detail = Band { height_mm: 4.0, elements: vec![el(field("amount"))], ..Band::default() };
        let sub = Content::Subreport {
            report: Box::new(child),
            dataset: "payments".into(),
            links: vec![SubreportLink { parent: "branch".into(), child: "branch".into() }],
            hide_when_empty: false,
            repeat_header: false,
            results: Vec::new(),
        };
        let mut r = Report::new("t");
        r.detail = Band {
            height_mm: 10.0,
            elements: vec![el(Content::Text { text: "Payments".into() }), Element { x_mm: 40.0, ..el(sub) }],
            hide_when_blank: true,
            ..Band::default()
        };
        // Branch and payment amount: Lyon only.
        let mut payments = rows();
        payments.rows.retain(|row| row[0] == Value::Text("Lyon".into()));
        let datasets = Datasets::from([("payments".to_owned(), Arc::new(payments))]);
        let texts = |r: &Report, data: &RowSet, datasets: &Datasets| -> Vec<String> {
            let doc = render(r, data, datasets, &Params::new(), &Cancel::default()).unwrap();
            doc.pages.iter().flat_map(|p| &p.items).map(|i| i.text.clone()).filter(|t| !t.is_empty()).collect()
        };
        // Lyon, Paris, Lyon: Paris has no payments, so its band (label and subreport titles) goes.
        let shown = texts(&r, &rows(), &datasets);
        assert_eq!(shown, ["Payments", "Paid", "10", "2.5", "Payments", "Paid", "10", "2.5"]);
        // A dataset that isn't there is not blank: the render says so.
        assert!(render(&r, &rows(), &Datasets::new(), &Params::new(), &Cancel::default()).is_err());

        // A report footer with a chart or a cross-tab: hidden with no rows, shown with some.
        let chart = Content::Chart {
            chart: ChartKind::Bar,
            category: "branch".into(),
            value: "amount".into(),
            function: AggregateFn::Sum,
            title: Some("By branch".into()),
            axis: false,
            hide_values: false,
            series: None,
            stacked: false,
            percent: false,
            more_values: Vec::new(),
            legend: None,
            line: None,
            x: None,
        };
        let crosstab = Content::Crosstab {
            rows: "branch".into(),
            columns: "branch".into(),
            value: "amount".into(),
            function: AggregateFn::Sum,
            totals: false,
            more_values: Vec::new(),
        };
        for content in [chart, crosstab] {
            let mut r = Report::new("t");
            r.report_footer = Band {
                height_mm: 40.0,
                elements: vec![el(Content::Text { text: "Summary".into() }), Element { y_mm: 5.0, height_mm: 30.0, ..el(content) }],
                hide_when_blank: true,
                ..Band::default()
            };
            let none = RowSet { columns: rows().columns, rows: Vec::new() };
            assert!(texts(&r, &none, &Datasets::new()).is_empty(), "{:?}", r.report_footer.elements[1].content);
            assert!(texts(&r, &rows(), &Datasets::new()).iter().any(|t| t == "Summary"));
        }
    }

    #[test]
    fn named_formulas_total_the_rows_of_their_group() {
        let formula = |name: &str, expression: &str| reportcraft_model::FormulaField { name: name.into(), expression: expression.into() };
        let group = |field: &str| Group {
            field: field.into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            restart_page_numbers: false,
            min_rows: None,
            header: Band::default(),
            footer: Band::default(),
        };
        let column = |r: &Report, name: &str| -> Vec<Value> {
            let out = formula::with_formulas(r, &rows(), &Params::new(), &Cancel::default()).unwrap().unwrap();
            let c = out.column_index(name).unwrap();
            out.rows.iter().map(|row| row[c].clone()).collect()
        };
        let mut r = Report::new("t");
        // Without groups, a total is the whole report's (numbers kept to 15 significant digits).
        r.formulas = vec![formula("share", "[amount] / SUM([amount])"), formula("lines", "COUNT([amount])")];
        assert_eq!(column(&r, "share"), [Value::Number(0.571428571428571), Value::Number(0.285714285714286), Value::Number(0.142857142857143)]);
        assert_eq!(column(&r, "lines"), vec![Value::Number(3.0); 3]);
        // With a group, each row's group (Lyon: 10 and 2.5); a formula reads another's total.
        r.groups.push(group("branch"));
        r.formulas.push(formula("top", "[share] = MAX([share])"));
        assert_eq!(column(&r, "share"), [Value::Number(0.8), Value::Number(1.0), Value::Number(0.2)]);
        assert_eq!(column(&r, "top"), [Value::Bool(true), Value::Bool(true), Value::Bool(false)]);
        // Groups on a named formula: computed first, then totalled over.
        r.groups = vec![group("size")];
        r.formulas = vec![formula("share", "[amount] / SUM([amount])"), formula("size", "IF([amount] >= 5, \"big\", \"small\")")];
        assert_eq!(column(&r, "share"), [Value::Number(0.666666666666667), Value::Number(0.333333333333333), Value::Number(1.0)]);
        // The layout shows them as any field.
        r.detail = Band { height_mm: 5.0, elements: vec![el(Content::Field { field: "share".into() })], ..Band::default() };
        r.detail.elements[0].format = Some(reportcraft_model::Format::Number { decimals: 2, grouping: false });
        let doc = render(&r, &rows(), &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
        assert_eq!(texts(&doc), ["0.67", "0.33", "1.00"]);
    }

    #[test]
    fn named_formulas_are_fields_and_formula_elements_summarise_their_band() {
        let f = |e: &str| el(Content::Formula { expression: e.into() });
        let mut r = Report::new("t");
        r.formulas = vec![
            reportcraft_model::FormulaField { name: "net".into(), expression: "[gross] * 0.8".into() },
            reportcraft_model::FormulaField { name: "gross".into(), expression: "[amount] * 10".into() },
            reportcraft_model::FormulaField { name: "size".into(), expression: "IF([gross] >= 50, \"big\", \"small\")".into() },
        ];
        r.groups.push(Group {
            field: "size".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band {
                height_mm: 6.0,
                elements: vec![f("UPPER([size]) & \" (\" & COUNT([net]) & \")\"")],
                page_break_before_if: None,
                visible_if: None,
                keep_with_next: false,
                can_shrink: false,
                page_break_after_if: None,
                rows_per_page: None,
                hide_on_first_page: false,
                hide_when_blank: false,
                fill_rows: false,
            },
            footer: Band {
                height_mm: 6.0,
                elements: vec![f("SUM([net])")],
                page_break_before_if: None,
                visible_if: None,
                keep_with_next: false,
                can_shrink: false,
                page_break_after_if: None,
                rows_per_page: None,
                hide_on_first_page: false,
                hide_when_blank: false,
                fill_rows: false,
            },
            restart_page_numbers: false,
            min_rows: None,
        });
        r.sort.push(reportcraft_model::SortKey { field: "net".into(), descending: true });
        let share = Element { format: Some(reportcraft_model::Format::Percent { decimals: 0 }), ..f("[net] / SUM([net])") };
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Field { field: "net".into() }), share],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        r.report_footer = Band {
            height_mm: 6.0,
            elements: vec![f("\"Total: \" & SUM([net]) & \" over \" & COUNTIF([size], \"big\") & \" big\"")],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        assert_eq!(texts(&doc), ["BIG (2)", "80", "67%", "40", "33%", "120", "SMALL (1)", "20", "100%", "20", "Total: 140 over 2 big"]);
    }

    #[test]
    fn formulas_read_typed_parameters_and_the_render_clock() {
        let mut r = Report::new("t");
        r.parameters = vec![
            reportcraft_model::Parameter {
                kind: reportcraft_model::ParamType::Number,
                ..reportcraft_model::Parameter::text("min", "", Some("4".into()))
            },
            reportcraft_model::Parameter { kind: reportcraft_model::ParamType::DateRange, ..reportcraft_model::Parameter::text("period", "", None) },
        ];
        let f = |e: &str| el(Content::Formula { expression: e.into() });
        r.report_header = Band {
            height_mm: 6.0,
            elements: vec![
                f("COUNTIF([amount], \">\" & PARAM(\"min\"))"),
                f("PARAM(\"period.to\") - PARAM(\"period.from\")"),
                f("TODAY() - PARAM(\"period.from\")"),
                Element {
                    format: Some(reportcraft_model::Format::Date { pattern: Some("%d/%m/%Y".into()), from: None }),
                    ..f("EOMONTH(PARAM(\"period.from\"), 0)")
                },
                f("1/0"),
            ],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let mut params = Params::new();
        params.insert("period".into(), "2026-10-01..2026-10-31".into());
        params.insert(PRINTED_AT.into(), "2026-11-11T09:30:00+01:00".into());
        assert_eq!(texts(&layout(&r, &rows(), &params).unwrap()), ["2", "30", "41", "31/10/2026", "#DIV/0!"]);
    }

    #[test]
    fn formulas_write_numbers_and_dates_in_the_report_language() {
        let mut r = Report::new("t");
        r.locale = "fr".into();
        let f = |e: &str| el(Content::Formula { expression: e.into() });
        r.report_footer = Band {
            height_mm: 6.0,
            elements: vec![
                f("\"Total : \" & SUM([amount]) * 100"),
                f("TEXT(SUM([amount]) * 100, \"#,##0.00 €\")"),
                f("TEXT(DATE(2026,11,11), \"dddd d mmmm\")"),
                f("VALUE(\"12,5\") * 2"),
            ],
            ..Band::default()
        };
        assert_eq!(texts(&layout(&r, &rows(), &Params::new()).unwrap()), ["Total : 1750", "1\u{202f}750,00 €", "mercredi 11 novembre", "25"]);
        r.locale = "en".into();
        assert_eq!(texts(&layout(&r, &rows(), &Params::new()).unwrap())[1], "1,750.00 €");
    }

    #[test]
    fn a_header_kept_with_the_next_band_never_ends_a_page() {
        let mut r = Report::new("t");
        // Body from 5 to 55 mm. After an 18 mm report header and Lyon (6 + 2 x 5 + 6 = 22 mm),
        // Paris' header ends at 51 mm and its first row would end at 56 mm: the header fits, its
        // row doesn't.
        r.page.height_mm = 60.0;
        r.page.margin_mm = 5.0;
        r.report_header = Band { height_mm: 18.0, elements: vec![el(Content::Text { text: "Title".into() })], ..Band::default() };
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band { height_mm: 6.0, elements: vec![el(Content::Field { field: "branch".into() })], ..Band::default() },
            footer: Band { height_mm: 6.0, elements: vec![el(Content::Text { text: "end".into() })], ..Band::default() },
            restart_page_numbers: false,
            min_rows: None,
        });
        r.detail = Band { height_mm: 5.0, elements: vec![el(Content::Field { field: "amount".into() })], ..Band::default() };
        let pages = |r: &Report| -> Vec<Vec<String>> {
            layout(r, &rows(), &Params::new()).unwrap().pages.iter().map(|p| p.items.iter().map(|i| i.text.clone()).collect()).collect()
        };
        assert_eq!(pages(&r), [vec!["Title", "Lyon", "10", "2.5", "end", "Paris"], vec!["5", "end"]], "the header alone at the bottom");
        if let Some(g) = r.groups.first_mut() {
            g.header.keep_with_next = true;
        }
        assert_eq!(pages(&r), [vec!["Title", "Lyon", "10", "2.5", "end"], vec!["Paris", "5", "end"]], "kept with its first row");
    }

    #[test]
    fn a_value_scale_has_round_steps_with_gridlines_and_the_bars_follow_it() {
        use reportcraft_model::{Align, ChartKind, Format};
        let chart = |axis, hide_values| Element {
            width_mm: 100.0,
            height_mm: 40.0,
            format: Some(Format::Number { decimals: 1, grouping: true }),
            ..el(Content::Chart {
                chart: ChartKind::Bar,
                category: "branch".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                title: Some("By branch".into()),
                axis,
                hide_values,
                series: None,
                stacked: false,
                percent: false,
                more_values: Vec::new(),
                legend: None,
                line: None,
                x: None,
            })
        };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 45.0, elements: vec![chart(true, false)], ..Band::default() };
        let items = |r: &Report| layout(r, &rows(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect::<Vec<_>>();
        let drawn = items(&r);
        let texts: Vec<&str> = drawn.iter().filter(|i| i.shape.is_none() && i.chart == Some(ChartPart::Drawn)).map(|i| i.text.as_str()).collect();
        // 26 mm of plot (40 less the title's 6 and 4 above and below) holds 4 steps of 6 mm:
        // 12.5 in steps of 5 up to 15, written without the format's decimal, which steps don't need.
        assert_eq!(texts, ["By branch", "0", "5", "10", "15", "12.5", "Lyon", "5.0", "Paris"]);
        let lines = |thickness: f64| -> Vec<&Item> {
            drawn.iter().filter(|i| matches!(&i.shape, Some(Shape::Line { thickness_mm, .. }) if (*thickness_mm - thickness).abs() < 1e-9)).collect()
        };
        let (grid, base) = (lines(0.1), lines(0.2));
        assert_eq!((grid.len(), base.len()), (3, 1), "a gridline at 5, 10 and 15, the baseline at 0");
        let base = base[0];
        let step = 26.0 / 3.0;
        for (i, g) in grid.iter().enumerate() {
            assert!((base.y_mm - g.y_mm - step * (i + 1) as f64).abs() < 1e-9, "gridline {i} at {}", g.y_mm);
        }
        // The scale's values sit right of the chart's left edge, before the plot, centred on their line.
        let (title, fifteen) = (&drawn[0], drawn.iter().find(|i| i.text == "15").unwrap());
        assert_eq!(fifteen.style.align, Align::Right);
        assert!((fifteen.y_mm + fifteen.height_mm / 2.0 - grid[2].y_mm).abs() < 1e-9);
        assert!((fifteen.x_mm - title.x_mm).abs() < 1e-9 && fifteen.x_mm + fifteen.width_mm < base.x_mm, "the scale on the left of the plot");
        assert!((base.x_mm + base.width_mm - title.x_mm - 100.0).abs() < 1e-9, "the plot ends at the chart's edge");
        let bars: Vec<&Item> = drawn.iter().filter(|i| matches!(&i.shape, Some(Shape::Rect { .. }))).collect();
        assert!((bars[0].height_mm - 12.5 / 15.0 * 26.0).abs() < 1e-9, "Lyon's bar on the scale: {}", bars[0].height_mm);
        assert!((bars[1].height_mm - 5.0 / 15.0 * 26.0).abs() < 1e-9 && (bars[1].y_mm - grid[0].y_mm).abs() < 1e-9, "Paris's bar reaches 5");
        // Without data labels, only the scale tells the values.
        r.report_footer.elements = vec![chart(true, true)];
        let drawn = items(&r);
        let texts: Vec<&str> = drawn.iter().filter(|i| i.shape.is_none() && i.chart == Some(ChartPart::Drawn)).map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["By branch", "0", "5", "10", "15", "Lyon", "Paris"]);
        // Without a scale, the chart is drawn as before: bars up to the largest total, no gridlines.
        r.report_footer.elements = vec![chart(false, false)];
        let drawn = items(&r);
        assert!(!drawn.iter().any(|i| matches!(&i.shape, Some(Shape::Line { thickness_mm, .. }) if *thickness_mm < 0.15)));
        let tallest = drawn.iter().filter(|i| matches!(&i.shape, Some(Shape::Rect { .. }))).map(|i| i.height_mm).fold(0.0, f64::max);
        assert!((tallest - 26.0).abs() < 1e-9);
    }

    #[test]
    fn charts_total_each_category_and_draw_bars_lines_and_wedges() {
        use reportcraft_model::ChartKind;
        let chart = |kind| Element {
            width_mm: 100.0,
            height_mm: 40.0,
            ..el(Content::Chart {
                chart: kind,
                category: "branch".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                title: Some("By branch".into()),
                axis: false,
                hide_values: false,
                series: None,
                stacked: false,
                percent: false,
                more_values: Vec::new(),
                legend: None,
                line: None,
                x: None,
            })
        };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 45.0, elements: vec![chart(ChartKind::Bar)], ..Band::default() };
        let items = |r: &Report| layout(r, &rows(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect::<Vec<_>>();
        let bars = items(&r);
        let texts: Vec<&str> = bars.iter().filter(|i| i.shape.is_none() && i.chart == Some(ChartPart::Drawn)).map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["By branch", "12.5", "Lyon", "5", "Paris"], "title, then each category's total and name in order");
        let heights: Vec<f64> = bars.iter().filter(|i| matches!(&i.shape, Some(Shape::Rect { .. }))).map(|i| i.height_mm).collect();
        assert_eq!(heights.len(), 2);
        assert!((heights[0] / heights[1] - 12.5 / 5.0).abs() < 1e-9, "bars in proportion: {heights:?}");
        r.report_footer.elements = vec![chart(ChartKind::Line)];
        let segments = items(&r).iter().filter(|i| matches!(&i.shape, Some(Shape::Line { thickness_mm, .. }) if *thickness_mm > 0.3)).count();
        assert_eq!(segments, 1, "two points, one segment");
        r.report_footer.elements = vec![chart(ChartKind::Pie)];
        let wedges: Vec<Vec<[f64; 2]>> = items(&r)
            .into_iter()
            .filter_map(|i| match i.shape {
                Some(Shape::Polygon { points, .. }) => Some(points),
                _ => None,
            })
            .collect();
        assert_eq!(wedges.len(), 2);
        // The wedges' angles share the full turn as 12.5 : 5.
        let angle = |w: &Vec<[f64; 2]>| {
            let ([cx, cy], first, last) = (w[0], w[1], w[w.len() - 1]);
            let a = |[x, y]: [f64; 2]| (y - cy).atan2(x - cx);
            (a(last) - a(first)).rem_euclid(std::f64::consts::TAU)
        };
        assert!((angle(&wedges[0]) / std::f64::consts::TAU - 12.5 / 17.5).abs() < 1e-6);
        assert!(items(&r).iter().any(|i| i.text.starts_with("Lyon  71.4 %")), "legend with shares");
    }

    #[test]
    fn kpi_tiles_total_their_rows_and_say_how_far_the_target_is() {
        let tile = |function, label: Option<&str>, target: Option<f64>, lower_is_better| Element {
            width_mm: 60.0,
            height_mm: 25.0,
            ..el(Content::Kpi {
                value: "amount".into(),
                function,
                label: label.map(str::to_owned),
                target: target.map(reportcraft_model::Target::Value),
                lower_is_better,
                trend: None,
            })
        };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 25.0, elements: vec![tile(AggregateFn::Sum, Some("Revenue"), Some(20.0), false)], ..Band::default() };
        let items = |r: &Report| layout(r, &rows(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect::<Vec<_>>();
        let drawn = items(&r);
        assert!(matches!(&drawn[0].shape, Some(Shape::Rect { fill: None, .. })), "a frame first: {:?}", drawn[0]);
        let texts: Vec<(&str, Option<reportcraft_model::Color>)> = drawn.iter().skip(1).map(|i| (i.text.as_str(), i.style.color)).collect();
        // 17.5 of 20: missed, in red; 87.5 % shown rounded.
        assert_eq!(texts, [("Revenue", Some(kpi::CAPTION_COLOR)), ("17.50", Some(kpi::BAD)), ("Target 20 · 88%", Some(kpi::BAD))]);
        // The total is the largest text, and fits the tile's width.
        let value = &drawn[2];
        assert!(value.style.size_pt > 20.0 && value.style.bold, "{value:?}");
        assert!(measure::width_mm("17.50", value.style.size_pt, true) <= (60.0 - 4.0) * 0.9 + 1e-9, "with room to spare");
        assert!(
            value.y_mm >= drawn[1].y_mm + drawn[1].height_mm && value.y_mm + value.height_mm <= drawn[3].y_mm + 1e-9,
            "between caption and target"
        );
        // Lower is better: 17.5 under 20 is good.
        r.report_footer.elements = vec![tile(AggregateFn::Sum, Some("Costs"), Some(20.0), true)];
        assert_eq!(items(&r)[2].style.color, Some(kpi::GOOD));
        // In French, with the field's name as caption when there is no label; no target, no colour.
        r.locale = "fr".into();
        r.report_footer.elements = vec![tile(AggregateFn::Sum, None, Some(10.0), false)];
        let fr: Vec<String> = items(&r).iter().skip(1).map(|i| i.text.clone()).collect();
        assert_eq!(fr, ["amount", "17,50", "Objectif 10 · 175\u{a0}%"]);
        r.report_footer.elements = vec![tile(AggregateFn::Count, Some("Rentals"), None, false)];
        let count = items(&r);
        assert_eq!(count.iter().skip(1).map(|i| i.text.as_str()).collect::<Vec<_>>(), ["Rentals", "3"]);
        assert_eq!(count[2].style.color, None);
        // In a group footer, each group's own total.
        r.locale = String::new();
        r.report_footer = Band::default();
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band::default(),
            footer: Band { height_mm: 25.0, elements: vec![tile(AggregateFn::Sum, Some("Branch"), None, false)], ..Band::default() },
            restart_page_numbers: false,
            min_rows: None,
        });
        let totals: Vec<String> = items(&r).iter().filter(|i| i.style.bold).map(|i| i.text.clone()).collect();
        assert_eq!(totals, ["12.50", "5"]);
    }

    #[test]
    fn a_kpi_trend_shows_the_last_periods_total_its_change_and_a_sparkline() {
        use reportcraft_model::{Period, Trend};
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let row = |date: Option<&str>, amount: f64, days: i64| {
            vec![date.map_or(Value::Null, |d| Value::Text(d.into())), Value::Number(amount), Value::Int(days)]
        };
        // July, September, October, November 2026 (none in August); two rows without a date.
        let rows = RowSet {
            columns: vec![col("date", FieldType::Text), col("amount", FieldType::Number), col("days", FieldType::Integer)],
            rows: vec![
                row(Some("2026-07-14"), 20.0, 1),
                row(Some("2026-09-03"), 50.0, 2),
                row(Some("2026-09-20"), 30.0, 4),
                row(Some("2026-10-10"), 80.0, 3),
                row(Some("2026-11-02"), 60.0, 6),
                row(Some("2026-11-15T10:30:00"), 40.0, 8),
                row(Some("soon"), 999.0, 1),
                row(None, 5.0, 1),
            ],
        };
        let tile = |value: &str, function, lower_is_better, height_mm| Element {
            width_mm: 60.0,
            height_mm,
            ..el(Content::Kpi {
                value: value.into(),
                function,
                label: Some("Revenue".into()),
                target: None,
                lower_is_better,
                trend: Some(Trend { date: "date".into(), period: Period::Month }),
            })
        };
        let drawn = |tile: Element, rows: &RowSet| -> Vec<Item> {
            let mut r = Report::new("t");
            r.report_footer = Band { height_mm: tile.height_mm, elements: vec![tile], ..Band::default() };
            layout(&r, rows, &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect()
        };
        let polygons = |items: &[Item], corners: usize| {
            items
                .iter()
                .filter(|i| matches!(&i.shape, Some(Shape::Polygon { points, .. }) if points.len() == corners))
                .cloned()
                .collect::<Vec<Item>>()
        };
        let segments = |items: &[Item]| items.iter().filter(|i| matches!(&i.shape, Some(Shape::Line { .. }))).count();
        // November's 100, named beside the caption; up 25 % on October's 80, an arrow up, green.
        let items = drawn(tile("amount", AggregateFn::Sum, false, 32.0), &rows);
        let texts: Vec<(&str, Option<reportcraft_model::Color>)> =
            items.iter().filter(|i| !i.text.is_empty()).map(|i| (i.text.as_str(), i.style.color)).collect();
        assert_eq!(texts, [("Revenue · Nov 2026", Some(kpi::CAPTION_COLOR)), ("100", None), ("25% vs Oct 2026", Some(kpi::GOOD))]);
        let arrow = polygons(&items, 3);
        let Some(Shape::Polygon { points, .. }) = arrow.first().and_then(|a| a.shape.clone()) else { panic!("no arrow: {items:?}") };
        assert!(points[2][1] < points[0][1], "pointing up: {points:?}");
        // Every month from July: August, without rows, sums to 0; the last point marked.
        assert_eq!((segments(&items), polygons(&items, 12).len()), (4, 1));
        let lowest =
            items.iter().filter(|i| matches!(&i.shape, Some(Shape::Line { .. }))).map(|i| i.y_mm.max(i.y_mm + i.height_mm)).fold(0.0, f64::max);
        let august = items.iter().find(|i| matches!(&i.shape, Some(Shape::Line { .. }))).map(|i| i.y_mm + i.height_mm).unwrap();
        assert!((august - lowest).abs() < 1e-9, "August at the bottom");
        // The average days, lower being better: up from 3 to 7 is bad; August has no average, so
        // the line breaks there.
        let items = drawn(tile("days", AggregateFn::Avg, true, 32.0), &rows);
        assert!(items.iter().any(|i| i.text == "133% vs Oct 2026" && i.style.color == Some(kpi::BAD)), "{items:?}");
        assert_eq!(segments(&items), 2);
        // A shorter tile gives up the sparkline, then the change, before the total gets small.
        let items = drawn(tile("amount", AggregateFn::Sum, false, 18.0), &rows);
        assert!(segments(&items) == 0 && items.iter().any(|i| i.text == "25% vs Oct 2026"), "{items:?}");
        let items = drawn(tile("amount", AggregateFn::Sum, false, 14.0), &rows);
        assert!(segments(&items) == 0 && polygons(&items, 3).is_empty() && items.iter().any(|i| i.text == "100"), "{items:?}");
        // No date that reads: the tile totals every row, as without a trend.
        let undated = RowSet { columns: rows.columns.clone(), rows: vec![row(Some("soon"), 7.0, 1), row(None, 5.0, 1)] };
        let texts: Vec<String> =
            drawn(tile("amount", AggregateFn::Sum, false, 32.0), &undated).into_iter().map(|i| i.text).filter(|t| !t.is_empty()).collect();
        assert_eq!(texts, ["Revenue", "12"]);
    }

    #[test]
    fn a_kpi_target_formula_is_worked_out_for_each_band_it_totals() {
        use reportcraft_model::{ParamType, Parameter, Target};
        let tile = |target: &str| Element {
            width_mm: 60.0,
            height_mm: 25.0,
            ..el(Content::Kpi {
                value: "amount".into(),
                function: AggregateFn::Sum,
                label: Some("Revenue".into()),
                target: Some(Target::Formula(target.into())),
                lower_is_better: false,
                trend: None,
            })
        };
        let footers = |r: &Report, params: &Params| -> Vec<(String, Option<reportcraft_model::Color>)> {
            let doc = layout(r, &rows(), params).unwrap();
            doc.pages.into_iter().flat_map(|p| p.items).filter(|i| i.text.starts_with("Target")).map(|i| (i.text, i.style.color)).collect()
        };
        // In each branch's footer, a target of 4 per rental there: Lyon 12.5 of 8, Paris 5 of 4.
        let mut r = Report::new("t");
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band::default(),
            footer: Band { height_mm: 25.0, elements: vec![tile("COUNT([amount]) * 4")], ..Band::default() },
            restart_page_numbers: false,
            min_rows: None,
        });
        let good = Some(kpi::GOOD);
        assert_eq!(footers(&r, &Params::new()), [("Target 8 · 156%".to_owned(), good), ("Target 4 · 125%".to_owned(), good)]);
        // A parameter: its default, or the value passed; one passed undeclared reads as a number too.
        r.groups.clear();
        r.parameters.push(Parameter { kind: ParamType::Number, ..Parameter::text("goal", "Goal", Some("30".into())) });
        r.report_footer = Band { height_mm: 25.0, elements: vec![tile(r#"PARAM("goal")"#)], ..Band::default() };
        assert_eq!(footers(&r, &Params::new()), [("Target 30 · 58%".to_owned(), Some(kpi::BAD))]);
        assert_eq!(footers(&r, &Params::from([("goal".to_owned(), "15".to_owned())])), [("Target 15 · 117%".to_owned(), good)]);
        r.parameters.clear();
        assert_eq!(footers(&r, &Params::from([("goal".to_owned(), " 17.5 ".to_owned())])), [("Target 17.50 · 100%".to_owned(), good)]);
        // A formula that gives no number: no target, no colour.
        r.report_footer.elements = vec![tile(r#""a lot""#)];
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        let drawn: Vec<&Item> = doc.pages.iter().flat_map(|p| &p.items).collect();
        assert!(drawn.iter().all(|i| !i.text.starts_with("Target")) && drawn.iter().all(|i| i.style.color != Some(kpi::BAD)), "{drawn:?}");
    }

    #[test]
    fn crowded_names_are_tilted_inside_the_chart_under_their_bars_and_pick_them() {
        use reportcraft_model::ChartKind;
        // A month of dates in a chart 85 mm wide: they don't fit level, even every other day.
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let rows = RowSet {
            columns: vec![col("day", FieldType::Text), col("amount", FieldType::Number)],
            rows: (1..=31).map(|d: u32| vec![Value::Text(format!("2026-10-{d:02}")), Value::Number(f64::from(d))]).collect(),
        };
        let mut r = Report::new("t");
        r.report_footer = Band {
            height_mm: 55.0,
            elements: vec![Element {
                width_mm: 85.0,
                height_mm: 50.0,
                ..el(Content::Chart {
                    chart: ChartKind::Bar,
                    category: "day".into(),
                    value: "amount".into(),
                    function: AggregateFn::Sum,
                    title: None,
                    axis: true,
                    hide_values: true,
                    series: None,
                    stacked: false,
                    percent: false,
                    more_values: Vec::new(),
                    legend: None,
                    line: None,
                    x: None,
                })
            }],
            ..Band::default()
        };
        let items: Vec<Item> = layout(&r, &rows, &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect();
        let Some(frame) = items.iter().find(|i| matches!(i.chart, Some(ChartPart::Frame(_)))) else { panic!("no chart") };
        let names: Vec<&Item> = items.iter().filter(|i| i.shape.is_none() && i.text.starts_with("2026-")).collect();
        // Every other day, whole.
        let expected: Vec<String> = (1..=31).step_by(2).map(|d| format!("2026-10-{d:02}")).collect();
        assert_eq!(names.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), expected);
        let (sin, cos) = 45f64.to_radians().sin_cos();
        for name in names {
            // Turned 45° about its top right corner.
            let Some(((px, py), a)) = name.turn() else { panic!("{name:?} is level") };
            assert!((a - 45f64.to_radians()).abs() < 1e-9 && name.style.align == Align::Right, "{name:?}");
            // Inside the chart: its start right of the chart's left edge, its lower corner above
            // the chart's bottom.
            assert!(px - name.width_mm * cos >= frame.x_mm - 1e-6, "{name:?}");
            assert!(py + name.width_mm * sin + name.height_mm * cos <= frame.y_mm + frame.height_mm + 1e-6, "{name:?}");
            // The end of its line centred under its bar, which it picks too.
            assert_eq!(name.pick.as_ref().map(|p| p.value.as_str()), Some(name.text.as_str()));
            let Some(bar) = items.iter().find(|i| matches!(i.shape, Some(Shape::Rect { .. })) && i.pick == name.pick) else { panic!("no bar") };
            assert!((px + name.height_mm * sin / 2.0 - (bar.x_mm + bar.width_mm / 2.0)).abs() < 1e-6, "{name:?} {bar:?}");
        }
    }

    #[test]
    fn a_turn_is_less_than_a_whole_turn_about_the_corner_the_text_is_aligned_to() {
        let item = |align, angle| Item {
            x_mm: 10.0,
            y_mm: 20.0,
            width_mm: 30.0,
            height_mm: 3.0,
            style: TextStyle { align, ..TextStyle::default() },
            text: "t".into(),
            shape: None,
            cell: None,
            pick: None,
            chart: None,
            angle,
        };
        let turn = |align, angle| item(align, angle).turn().map(|((x, y), a)| (x, y, (a.to_degrees() * 1e6).round() / 1e6));
        assert_eq!(turn(Align::Right, Some(45.0)), Some((40.0, 20.0, 45.0)));
        assert_eq!(turn(Align::Center, Some(405.0)), Some((25.0, 20.0, 45.0)));
        assert_eq!(turn(Align::Left, Some(-90.0)), Some((10.0, 20.0, 270.0)));
        for angle in [None, Some(0.0), Some(-720.0), Some(f64::NAN), Some(f64::INFINITY)] {
            assert_eq!(turn(Align::Right, angle), None, "{angle:?}");
        }
    }

    #[test]
    fn chart_and_crosstab_items_pick_the_category_they_stand_for() {
        use reportcraft_model::ChartKind;
        let chart = |kind| Element {
            width_mm: 100.0,
            height_mm: 40.0,
            ..el(Content::Chart {
                chart: kind,
                category: "branch".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                title: Some("T".into()),
                axis: false,
                hide_values: false,
                series: None,
                stacked: false,
                percent: false,
                more_values: Vec::new(),
                legend: None,
                line: None,
                x: None,
            })
        };
        let mut r = Report::new("t");
        let items = |r: &Report| layout(r, &rows(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect::<Vec<_>>();
        let picked =
            |items: &[Item], value: &str| items.iter().filter(|i| i.pick.as_ref().is_some_and(|p| p.field == "branch" && p.value == value)).count();
        // Bars: the bar, its value and its name; the title and the axis pick nothing.
        r.report_footer = Band { height_mm: 45.0, elements: vec![chart(ChartKind::Bar)], ..Band::default() };
        let bars = items(&r);
        assert_eq!((picked(&bars, "Lyon"), picked(&bars, "Paris")), (3, 3));
        assert!(bars.iter().filter(|i| i.text == "T" || matches!(i.shape, Some(Shape::Line { .. }))).all(|i| i.pick.is_none()));
        // A line: the marker, the value and the name, not the segment between two categories.
        r.report_footer.elements = vec![chart(ChartKind::Line)];
        let line = items(&r);
        assert_eq!((picked(&line, "Lyon"), picked(&line, "Paris")), (3, 3));
        assert!(line.iter().filter(|i| matches!(i.shape, Some(Shape::Line { thickness_mm, .. }) if thickness_mm > 0.3)).all(|i| i.pick.is_none()));
        // A pie: the wedge, the legend's swatch and text.
        r.report_footer.elements = vec![chart(ChartKind::Pie)];
        let pie = items(&r);
        assert!(pie.iter().any(|i| matches!(i.shape, Some(Shape::Polygon { .. })) && i.pick.as_ref().is_some_and(|p| p.value == "Paris")));
        assert_eq!(picked(&pie, "Lyon"), 3);
        // A cross-tab: its line headings (and column headings) pick; the numbers don't.
        r.report_footer.elements = vec![Element {
            width_mm: 100.0,
            height_mm: 30.0,
            ..el(Content::Crosstab {
                rows: "branch".into(),
                columns: "branch".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                totals: true,
                more_values: Vec::new(),
            })
        }];
        let table = items(&r);
        assert_eq!((picked(&table, "Lyon"), picked(&table, "Paris")), (2, 2), "line and column heading");
        assert!(table.iter().filter(|i| i.cell.is_some()).all(|i| i.pick.is_none()));
    }

    #[test]
    fn filters_narrow_the_totals_and_slicers_list_every_value_with_the_kept_ones_ticked() {
        let mut r = Report::new("t");
        r.formulas = vec![reportcraft_model::FormulaField { name: "size".into(), expression: r#"IF([amount] > 4, "big", "small")"#.into() }];
        let slicer = |field: &str| Element {
            width_mm: 50.0,
            height_mm: 40.0,
            ..el(Content::Slicer { field: field.into(), label: None, display: reportcraft_model::SlicerDisplay::List })
        };
        let total = Element { y_mm: 45.0, ..el(Content::Aggregate { function: AggregateFn::Sum, field: "amount".into() }) };
        r.report_footer = Band { height_mm: 60.0, elements: vec![slicer("branch"), total], ..Band::default() };
        let view = |r: &Report, filters: &[Filter]| {
            render_view(r, &rows(), &Datasets::new(), &Params::new(), &Cancel::default(), &NoPictureFiles, filters)
                .unwrap()
                .pages
                .into_iter()
                .flat_map(|p| p.items)
                .collect::<Vec<_>>()
        };
        let filter =
            |field: &str, values: &[&str]| Filter { field: field.into(), values: values.iter().map(|v| (*v).to_owned()).collect(), range: None };
        let ticked = |items: &[Item]| -> Vec<String> {
            items
                .iter()
                .filter(|i| matches!(&i.shape, Some(Shape::Rect { fill: Some(_), .. })) && i.pick.is_some())
                .filter_map(|i| i.pick.as_ref().map(|p| p.value.clone()))
                .collect()
        };
        let text = |items: &[Item], t: &str| items.iter().any(|i| i.text == t);
        // No filter: both branches listed, none ticked, every row totalled.
        let all = view(&r, &[]);
        assert!(text(&all, "branch") && text(&all, "Lyon") && text(&all, "Paris") && text(&all, "17.5"));
        assert!(ticked(&all).is_empty());
        // Paris kept: the total is Paris's, the slicer still lists Lyon, Paris ticked; each line picks.
        let paris = view(&r, &[filter("branch", &["Paris"])]);
        assert!(text(&paris, "5") && !text(&paris, "17.5") && text(&paris, "Lyon"), "{:?}", texts_of(&paris));
        assert_eq!(ticked(&paris), ["Paris"]);
        assert_eq!(paris.iter().filter(|i| i.pick.as_ref().is_some_and(|p| p.field == "branch" && p.value == "Lyon")).count(), 2, "box and text");
        // A filter on a named formula, computed before filtering; one on an unknown field is ignored.
        let big = view(&r, &[filter("size", &["big"]), filter("nothing", &["x"])]);
        assert!(text(&big, "15"), "{:?}", texts_of(&big));
        // More values than lines: the last line says how many are left out.
        r.report_footer.elements = vec![Element { height_mm: 20.0, ..slicer("amount") }];
        let short = view(&r, &[]);
        assert!(short.iter().any(|i| i.text == "… +2"), "{:?}", texts_of(&short));
    }

    #[test]
    fn a_range_keeps_numbers_between_numbers_and_dates_by_the_day() {
        let range = |from: Option<&str>, to: Option<&str>| Range { from: from.map(str::to_owned), to: to.map(str::to_owned) };
        let text = |t: &str| Value::Text(t.into());
        let r = range(Some("2.5"), Some("10"));
        assert!(r.keeps(&Value::Int(10)) && r.keeps(&Value::Number(2.5)) && r.keeps(&text(" 7 ")));
        assert!(!r.keeps(&Value::Int(11)) && !r.keeps(&Value::Number(2.49)) && !r.keeps(&Value::Null) && !r.keeps(&Value::Bool(true)));
        // The last day is kept whole; a bound that isn't a date keeps no date.
        let march = range(Some("2026-03-01"), Some("2026-03-31"));
        assert!(march.keeps(&text("2026-03-31T23:59:00")) && march.keeps(&text("2026-03-01")) && !march.keeps(&text("2026-02-28 23:00")));
        assert!(!march.keeps(&text("soon")) && !march.keeps(&text("")) && !march.keeps(&Value::Int(5)));
        assert!(range(None, Some("2026-01-01")).keeps(&text("1999-12-31")) && range(Some("2026-01-01"), None).keeps(&text("2099-01-01")));
        assert!(!range(Some("abc"), None).keeps(&Value::Int(5)));
        assert!(Range::reads("2026-03-31") && Range::reads("-4.5") && !Range::reads("soon") && !Range::reads("NaN"));
        // In a filter, with values or alone; the rows it keeps.
        let kept = |filter: Filter| filtered(&rows(), &[filter]).map(|rs| rs.rows.len());
        let f =
            |values: &[&str], r: Option<Range>| Filter { field: "amount".into(), values: values.iter().map(|v| (*v).to_owned()).collect(), range: r };
        assert_eq!(kept(f(&[], Some(range(Some("3"), None)))), Some(2));
        assert_eq!(kept(f(&["10", "2.5"], Some(range(None, Some("5"))))), Some(1));
        assert_eq!(kept(f(&[], None)), Some(3), "nothing asked: every row");
    }

    #[test]
    fn a_slicer_shows_as_a_drop_down_or_a_range_and_opens_its_choices() {
        use reportcraft_model::SlicerDisplay;
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let row = |branch: Option<&str>, date: &str, amount: f64| {
            vec![branch.map_or(Value::Null, |b| Value::Text(b.into())), Value::Text(date.into()), Value::Number(amount)]
        };
        let data = RowSet {
            columns: vec![col("branch", FieldType::Text), col("date", FieldType::Text), col("amount", FieldType::Number)],
            rows: vec![
                row(Some("Paris"), "2026-01-10", 40.0),
                row(Some("Lyon"), "2026-01-10T15:00:00", 10.0),
                row(Some("Annecy"), "2026-03-01", 30.0),
                row(None, "2026-05-31", 20.0),
                row(Some("Lyon"), "later", 50.0),
            ],
        };
        let slicer = |field: &str, display, width_mm| Element {
            width_mm,
            height_mm: 22.0,
            ..el(Content::Slicer { field: field.into(), label: None, display })
        };
        let view = |element: Element, filters: &[Filter]| {
            let mut r = Report::new("t");
            r.report_footer = Band { height_mm: 22.0, elements: vec![element], ..Band::default() };
            render_view(&r, &data, &Datasets::new(), &Params::new(), &Cancel::default(), &NoPictureFiles, filters)
                .unwrap()
                .pages
                .into_iter()
                .flat_map(|p| p.items)
                .collect::<Vec<_>>()
        };
        let keep = |field: &str, values: &[&str], range: Option<(&str, &str)>| Filter {
            field: field.into(),
            values: values.iter().map(|v| (*v).to_owned()).collect(),
            range: range.map(|(a, b)| Range { from: Some(a.into()), to: Some(b.into()) }),
        };
        let texts = |items: &[Item]| items.iter().filter(|i| !i.text.is_empty()).map(|i| (i.text.clone(), i.style.bold)).collect::<Vec<_>>();
        let choices = |items: &[Item]| items.first().and_then(|i| i.pick.clone()).and_then(|p| p.choices);
        // A drop-down: "All", an arrow, and its whole frame offering every value, the blank last.
        let all = view(slicer("branch", SlicerDisplay::Dropdown, 50.0), &[]);
        assert_eq!(texts(&all), [("branch".to_owned(), false), ("All".to_owned(), false)]);
        assert_eq!(all.iter().filter(|i| matches!(&i.shape, Some(Shape::Polygon { points, .. }) if points.len() == 3)).count(), 1);
        let offered = choices(&all).unwrap();
        assert!(!offered.range);
        let keys: Vec<(&str, &str)> = offered.values.iter().map(|c| (c.key.as_str(), c.text.as_str())).collect();
        assert_eq!(keys, [("Annecy", "Annecy"), ("Lyon", "Lyon"), ("Paris", "Paris"), ("", "(blank)")]);
        assert!(all.iter().skip(1).all(|i| i.pick.is_none()), "only the frame picks");
        // The values kept, in the slicer's order and bold; the first and how many more when they
        // don't fit.
        let two = view(slicer("branch", SlicerDisplay::Dropdown, 50.0), &[keep("branch", &["Paris", "Annecy"], None)]);
        assert_eq!(texts(&two).last(), Some(&("Annecy, Paris".to_owned(), true)));
        let narrow = view(slicer("branch", SlicerDisplay::Dropdown, 20.0), &[keep("branch", &["Paris", "Annecy", ""], None)]);
        assert_eq!(texts(&narrow).last(), Some(&("Annecy +2".to_owned(), true)));
        // A range over the days of the dates (the afternoon of January 10 is that day; "later"
        // isn't a date): from the first to the last, the whole track kept.
        let span = view(slicer("date", SlicerDisplay::Range, 60.0), &[]);
        assert_eq!(texts(&span), [("date".to_owned(), false), ("2026-01-10".to_owned(), false), ("2026-05-31".to_owned(), false)]);
        let offered = choices(&span).unwrap();
        assert!(offered.range);
        assert_eq!(offered.values.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(), ["2026-01-10", "2026-03-01", "2026-05-31"]);
        let bars = |items: &[Item]| {
            items
                .iter()
                .filter(|i| matches!(&i.shape, Some(Shape::Rect { border_mm, .. }) if *border_mm == 0.0))
                .map(|i| (i.x_mm, i.width_mm))
                .collect::<Vec<_>>()
        };
        let [(track_x, track_w), kept_bar] = bars(&span)[..] else { panic!("{:?}", bars(&span)) };
        assert_eq!(kept_bar, (track_x, track_w));
        // A range kept: its bounds bold, the part kept from March 1 (50 of 141 days in) to the end.
        let march = view(slicer("date", SlicerDisplay::Range, 60.0), &[keep("date", &[], Some(("2026-03-01", "2026-12-31")))]);
        assert_eq!(texts(&march)[1..], [("2026-03-01".to_owned(), true), ("2026-12-31".to_owned(), true)]);
        let [_, (x, w)] = bars(&march)[..] else { panic!("{:?}", bars(&march)) };
        assert!((x - (track_x + track_w * 50.0 / 141.0)).abs() < 1e-9 && (x + w - (track_x + track_w)).abs() < 1e-9, "{x} {w}");
        // Numbers in the element's format; a field with neither numbers nor dates offers nothing.
        let money = Element {
            format: Some(reportcraft_model::Format::Currency { symbol: "€".into(), decimals: 0, symbol_after: true }),
            ..slicer("amount", SlicerDisplay::Range, 60.0)
        };
        assert_eq!(texts(&view(money, &[]))[1..], [("10\u{a0}€".to_owned(), false), ("50\u{a0}€".to_owned(), false)]);
        let words = view(slicer("branch", SlicerDisplay::Range, 60.0), &[]);
        assert!(choices(&words).is_none() && texts(&words)[1..] == [("–".to_owned(), false), ("–".to_owned(), false)], "{:?}", texts(&words));
    }

    #[test]
    fn a_line_on_its_own_scale_on_the_right_shares_the_gridlines_and_its_values_make_way() {
        use reportcraft_model::{Align, ChartKind, ChartValue};
        let chart = |axis: bool, values: bool| {
            let mut chart = split_chart(ChartKind::Bar, false);
            if let Content::Chart { series, line, axis: a, hide_values, .. } = &mut chart.content {
                *series = None;
                *line = Some(Box::new(ChartValue { value: "kind".into(), function: Some(AggregateFn::Count), format: None }));
                (*a, *hide_values) = (axis, !values);
            }
            chart
        };
        let items_of = |chart: Element, filters: &[Filter]| {
            let mut r = Report::new("t");
            r.report_footer = Band { height_mm: 45.0, elements: vec![chart], ..Band::default() };
            render_view(&r, &sales_and_rentals(), &Datasets::new(), &Params::new(), &Cancel::default(), &NoPictureFiles, filters)
                .unwrap()
                .pages
                .into_iter()
                .flat_map(|p| p.items)
                .collect::<Vec<Item>>()
        };
        let points = |items: &[Item]| items.iter().filter(|i| (i.width_mm - 1.2).abs() < 1e-9 && i.pick.is_some()).cloned().collect::<Vec<Item>>();
        let mid = |i: &Item| i.y_mm + i.height_mm / 2.0;
        let items = items_of(chart(true, false), &[]);
        // The kinds counted: Lyon 3, Paris 1, Nice 1, in the colour after the bars', in the frame.
        let Some(ChartPart::Frame(frame)) = &items[0].chart else { panic!("no frame") };
        let line = frame.line.as_ref().unwrap();
        assert_eq!((line.value.as_str(), line.totals.as_slice()), ("kind", &[Some(3.0), Some(1.0), Some(1.0)][..]));
        assert_eq!(line.colour, chart::PALETTE[1]);
        // Its scale right of the plot, in plain numbers, each value at the height of one on the left.
        let base = items.iter().find(|i| matches!(&i.shape, Some(Shape::Line { thickness_mm, .. }) if (*thickness_mm - 0.2).abs() < 1e-9)).unwrap();
        let left: Vec<&Item> = items.iter().filter(|i| i.style.align == Align::Right && !i.text.is_empty()).collect();
        let right: Vec<&Item> = items.iter().filter(|i| i.style.align == Align::Left && i.x_mm > base.x_mm + base.width_mm).collect();
        let texts: Vec<&str> = right.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(texts.first(), Some(&"0"), "{texts:?}");
        assert!(right.len() == left.len() && right.iter().all(|r| left.iter().any(|l| (mid(l) - mid(r)).abs() < 1e-9)), "{texts:?}");
        // Lyon's point at 3 on it; the points pick their branch, the segments between them nothing.
        let on_line = points(&items);
        let three = right.iter().find(|i| i.text == "3").unwrap();
        assert!(on_line.len() == 3 && (on_line[0].y_mm + 0.6 - mid(three)).abs() < 1e-9, "{on_line:?}");
        assert!(on_line[0].pick.as_ref().is_some_and(|p| p.field == "branch" && p.value == "Lyon"));
        let segments = items.iter().filter(|i| matches!(&i.shape, Some(Shape::Line { thickness_mm, .. }) if *thickness_mm > 0.3) && i.width_mm > 5.0);
        assert!(segments.clone().count() == 2 && segments.into_iter().all(|i| i.pick.is_none()));
        // In the legend after the bars' value: a stroke through a point.
        assert!(items.iter().any(|i| i.text == "amount") && items.iter().any(|i| i.text == "kind"));
        assert!(
            items
                .iter()
                .any(|i| matches!(&i.shape, Some(Shape::Line { color, .. }) if color == chart::PALETTE[1]) && (i.width_mm - 2.6).abs() < 1e-9)
        );
        // Values written, no scale: Lyon's count makes way for the bar's total, under its point.
        let items = items_of(chart(false, true), &[]);
        let three = items.iter().find(|i| i.text == "3").unwrap();
        assert!(items.iter().any(|i| i.text == "16") && three.y_mm > points(&items)[0].y_mm, "{three:?}");
        // Highlighted by a filter on Lyon: the other branches' points fade.
        let lyon = [Filter { field: "branch".into(), values: vec!["Lyon".into()], range: None }];
        let fills: Vec<String> = points(&items_of(chart(true, false), &lyon))
            .into_iter()
            .filter_map(|i| match i.shape {
                Some(Shape::Rect { fill, .. }) => fill,
                _ => None,
            })
            .collect();
        assert!(fills.len() == 3 && fills[0] == chart::PALETTE[1] && fills[1] != fills[0] && fills[1] == fills[2], "{fills:?}");
    }

    /// Branches and kinds with an amount and days rented: Rome has no days.
    fn amounts_and_days() -> RowSet {
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let row = |b: &str, k: &str, a: f64, d: Option<f64>| {
            vec![Value::Text(b.into()), Value::Text(k.into()), Value::Number(a), d.map_or(Value::Null, Value::Number)]
        };
        RowSet {
            columns: vec![
                col("branch", FieldType::Text),
                col("kind", FieldType::Text),
                col("amount", FieldType::Number),
                col("days", FieldType::Number),
            ],
            rows: vec![
                row("Lyon", "Sale", 100.0, Some(30.0)),
                row("Lyon", "Rent", 60.0, Some(50.0)),
                row("Paris", "Rent", 120.0, Some(70.0)),
                row("Nice", "Sale", 140.0, Some(20.0)),
                row("Rome", "Sale", 150.0, None),
            ],
        }
    }

    /// A scatter of the amount (up) by the days (across) of each branch, 100 × 60 mm.
    fn scatter(series: Option<&str>, axis: bool) -> Element {
        let mut chart = split_chart(reportcraft_model::ChartKind::Scatter, false);
        (chart.width_mm, chart.height_mm) = (100.0, 60.0);
        if let Content::Chart { series: s, x, axis: a, .. } = &mut chart.content {
            *s = series.map(Into::into);
            *x = Some(Box::new(reportcraft_model::ChartValue { value: "days".into(), function: None, format: None }));
            *a = axis;
        }
        chart
    }

    fn footer_items(chart: Element, rows: &RowSet, filters: &[Filter]) -> Vec<Item> {
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 65.0, elements: vec![chart], ..Band::default() };
        render_view(&r, rows, &Datasets::new(), &Params::new(), &Cancel::default(), &NoPictureFiles, filters)
            .unwrap()
            .pages
            .into_iter()
            .flat_map(|p| p.items)
            .collect()
    }

    /// A scatter's points: their centres and colours, in the order drawn.
    fn dots(items: &[Item]) -> Vec<((f64, f64), String, Option<Pick>)> {
        items
            .iter()
            .filter_map(|i| match &i.shape {
                Some(Shape::Polygon { fill, .. }) => Some(((i.x_mm + i.width_mm / 2.0, i.y_mm + i.height_mm / 2.0), fill.clone(), i.pick.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_scatter_puts_each_category_at_its_two_totals_on_scales_of_their_own_range() {
        use reportcraft_model::Align;
        let items = footer_items(scatter(None, true), &amounts_and_days(), &[]);
        // Rome has no days: no point. The frame has each branch's amount and days.
        let Some(ChartPart::Frame(frame)) = &items[0].chart else { panic!("no frame") };
        assert_eq!(frame.categories, ["Lyon", "Paris", "Nice"]);
        assert_eq!(frame.totals, [[Some(160.0)], [Some(120.0)], [Some(140.0)]]);
        let x = frame.x.as_ref().unwrap();
        assert_eq!((x.value.as_str(), x.totals.as_slice()), ("days", &[vec![Some(80.0)], vec![Some(70.0)], vec![Some(20.0)]][..]));
        // Scales over the values only: 120..160 up, 20..80 across, no zero; the fields named.
        let up: Vec<&Item> = items.iter().filter(|i| i.style.align == Align::Right && i.text.parse::<f64>().is_ok()).collect();
        let across: Vec<&Item> = items.iter().filter(|i| i.style.align == Align::Center && i.text.parse::<f64>().is_ok()).collect();
        let texts = |v: &[&Item]| v.iter().map(|i| i.text.clone()).collect::<Vec<String>>();
        assert_eq!((texts(&up).first().cloned(), texts(&up).last().cloned()), (Some("120".into()), Some("160".into())), "{:?}", texts(&up));
        assert_eq!((texts(&across).first().cloned(), texts(&across).last().cloned()), (Some("20".into()), Some("80".into())), "{:?}", texts(&across));
        assert!(items.iter().any(|i| i.text == "amount") && items.iter().any(|i| i.text == "days"));
        // Each point at its scales' values: Lyon at 80 across and 160 up; Nice at 20 and 140.
        let at =
            |labels: &[&Item], t: &str| labels.iter().find(|i| i.text == t).map(|i| (i.x_mm + i.width_mm / 2.0, i.y_mm + i.height_mm / 2.0)).unwrap();
        let points = dots(&items);
        assert_eq!(points.len(), 3);
        let ((lx, ly), colour, pick) = &points[0];
        assert!((lx - at(&across, "80").0).abs() < 1e-9 && (ly - at(&up, "160").1).abs() < 1e-9, "{:?}", points[0]);
        assert_eq!(colour, chart::PALETTE[0]);
        assert!(pick.as_ref().is_some_and(|p| p.field == "branch" && p.value == "Lyon"));
        let ((nx, ny), ..) = &points[2];
        assert!((nx - at(&across, "20").0).abs() < 1e-9 && (ny - at(&up, "140").1).abs() < 1e-9);
        // Each name beside its point, picking its branch; Rome's nowhere.
        for (name, ((px, py), ..)) in ["Lyon", "Paris", "Nice"].iter().zip(&points) {
            let it = items.iter().find(|i| i.text == *name).unwrap();
            let beside = (it.y_mm + it.height_mm / 2.0 - py).abs() < 1e-9 || (it.x_mm + it.width_mm / 2.0 - px).abs() < 1e-9;
            assert!(beside && it.pick.as_ref().is_some_and(|p| p.field == "branch" && p.value == *name), "{it:?}");
        }
        assert!(!items.iter().any(|i| i.text == "Rome"));
        // Without names, nor scales: the points alone, over the values with some room.
        let mut bare = scatter(None, false);
        if let Content::Chart { hide_values, .. } = &mut bare.content {
            *hide_values = true;
        }
        let items = footer_items(bare, &amounts_and_days(), &[]);
        assert!(items.iter().all(|i| i.text.is_empty()) && dots(&items).len() == 3, "{items:?}");
        // No value across: nothing drawn.
        let mut none = scatter(None, true);
        if let Content::Chart { x, .. } = &mut none.content {
            *x = None;
        }
        assert!(dots(&footer_items(none, &amounts_and_days(), &[])).is_empty());
    }

    #[test]
    fn a_scatter_colours_its_series_and_fades_what_a_filter_leaves_out() {
        let items = footer_items(scatter(Some("kind"), true), &amounts_and_days(), &[]);
        // A point per branch and kind: Lyon's sale and rent, Paris's rent, Nice's sale.
        let fills: Vec<String> = dots(&items).into_iter().map(|d| d.1).collect();
        let (sale, rent) = (chart::PALETTE[0].to_owned(), chart::PALETTE[1].to_owned());
        assert_eq!(fills, [sale.clone(), rent.clone(), rent.clone(), sale.clone()]);
        // The kinds in a legend that picks them.
        let legend = items.iter().find(|i| i.text == "Rent").unwrap();
        assert!(legend.pick.as_ref().is_some_and(|p| p.field == "kind" && p.value == "Rent"));
        let Some(ChartPart::Frame(frame)) = &items[0].chart else { panic!("no frame") };
        assert_eq!(frame.totals, [[Some(100.0), Some(60.0)], [None, Some(120.0)], [Some(140.0), None]]);
        // Highlighted by a filter on Lyon: every point drawn, the other branches' faded.
        let lyon = [Filter { field: "branch".into(), values: vec!["Lyon".into()], range: None }];
        let fills: Vec<String> = dots(&footer_items(scatter(Some("kind"), true), &amounts_and_days(), &lyon)).into_iter().map(|d| d.1).collect();
        assert!(fills.len() == 4 && fills[0] == sale && fills[1] == rent && fills[2] != rent && fills[3] != sale, "{fills:?}");
    }

    #[test]
    fn scatter_names_make_way_for_other_points_and_names() {
        // Eleven branches crowded together, one far away: the names written overlap nothing.
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let rows = RowSet {
            columns: vec![
                col("branch", FieldType::Text),
                col("kind", FieldType::Text),
                col("amount", FieldType::Number),
                col("days", FieldType::Number),
            ],
            rows: (0..12)
                .map(|k| {
                    let (amount, days) = if k == 11 { (200.0, 50.0) } else { (100.0 + f64::from(k) / 100.0, 10.0 + f64::from(k * 7 % 5)) };
                    vec![Value::Text(format!("Branch {k}")), Value::Text("Sale".into()), Value::Number(amount), Value::Number(days)]
                })
                .collect(),
        };
        let items = footer_items(scatter(None, true), &rows, &[]);
        let points = dots(&items);
        let names: Vec<&Item> = items.iter().filter(|i| i.text.starts_with("Branch")).collect();
        assert!(points.len() == 12 && !names.is_empty() && names.len() < 12, "{}", names.len());
        let boxes = |i: &Item| (i.x_mm, i.y_mm, i.x_mm + i.width_mm, i.y_mm + i.height_mm);
        let apart =
            |a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| a.2 <= b.0 + 1e-9 || b.2 <= a.0 + 1e-9 || a.3 <= b.1 + 1e-9 || b.3 <= a.1 + 1e-9;
        for (k, a) in names.iter().enumerate() {
            assert!(names.iter().skip(k + 1).all(|b| apart(boxes(a), boxes(b))), "{a:?}");
            let own = a.pick.as_ref().map(|p| p.value.clone());
            let others = items.iter().filter(|i| matches!(i.shape, Some(Shape::Polygon { .. })) && i.pick.as_ref().map(|p| p.value.clone()) != own);
            assert!(others.into_iter().all(|d| apart(boxes(a), boxes(d))), "{a:?}");
        }
    }

    #[test]
    fn a_legend_goes_above_below_left_or_right_of_the_plot_or_nowhere_and_still_picks() {
        use reportcraft_model::{ChartKind, LegendPosition};
        let items_with = |kind, legend| {
            let mut chart = split_chart(kind, false);
            if let Content::Chart { legend: at, .. } = &mut chart.content {
                *at = legend;
            }
            let mut r = Report::new("t");
            r.report_footer = Band { height_mm: 45.0, elements: vec![chart], ..Band::default() };
            layout(&r, &sales_and_rentals(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect::<Vec<Item>>()
        };
        let find = |items: &[Item], t: &str| items.iter().find(|i| i.text == t).cloned().unwrap_or_else(|| panic!("no {t:?}"));
        let base = |items: &[Item]| {
            items.iter().find(|i| matches!(&i.shape, Some(Shape::Line { thickness_mm, .. }) if (*thickness_mm - 0.2).abs() < 1e-9)).cloned().unwrap()
        };
        // Above by default; below the names; a click on an entry filters on its series wherever it is.
        let top = items_with(ChartKind::Bar, None);
        assert!(find(&top, "Sale").y_mm < base(&top).y_mm);
        let bottom = items_with(ChartKind::Bar, Some(LegendPosition::Bottom));
        let lyon = find(&bottom, "Lyon");
        assert!(find(&bottom, "Sale").y_mm > lyon.y_mm + lyon.height_mm, "under the names");
        assert!(find(&bottom, "Rent").pick.as_ref().is_some_and(|p| p.field == "kind" && p.value == "Rent"));
        // In a column right or left of the plot, which gives it the room.
        let right = items_with(ChartKind::Line, Some(LegendPosition::Right));
        let (sale, rent, axis) = (find(&right, "Sale"), find(&right, "Rent"), base(&right));
        assert!(sale.x_mm > axis.x_mm + axis.width_mm && (sale.x_mm - rent.x_mm).abs() < 1e-9 && rent.y_mm > sale.y_mm, "one per line");
        let left = items_with(ChartKind::Bar, Some(LegendPosition::Left));
        assert!(find(&left, "Sale").x_mm + find(&left, "Sale").width_mm < base(&left).x_mm);
        // None: no entry; the pie centred, its legend below it when asked.
        assert!(!items_with(ChartKind::Bar, Some(LegendPosition::Hidden)).iter().any(|i| i.text == "Sale"));
        let pie = items_with(ChartKind::Pie, Some(LegendPosition::Bottom));
        let wedge = pie.iter().find(|i| matches!(i.shape, Some(Shape::Polygon { .. }))).cloned().unwrap();
        let share = pie.iter().find(|i| i.text.starts_with("Lyon")).cloned().unwrap();
        assert!(share.y_mm > wedge.y_mm + wedge.height_mm && share.pick.as_ref().is_some_and(|p| p.value == "Lyon"), "{share:?}");
        let hidden = items_with(ChartKind::Pie, Some(LegendPosition::Hidden));
        let wedge = hidden.iter().find(|i| matches!(i.shape, Some(Shape::Polygon { .. }))).cloned().unwrap();
        assert!(((wedge.x_mm + wedge.width_mm / 2.0) - (15.0 + 45.0)).abs() < 1e-6, "centred in the 90 mm: {wedge:?}");
        assert!(!hidden.iter().any(|i| i.text.contains('%')));
    }

    #[test]
    fn several_value_fields_are_the_series_named_by_their_fields_with_a_legend_that_picks_nothing() {
        use reportcraft_model::ChartKind;
        let mut chart = split_chart(ChartKind::Bar, false);
        if let Content::Chart { value, more_values, .. } = &mut chart.content {
            // The amount and twice it (a formula); `series` ("kind") is then ignored.
            (*value, *more_values) = ("amount".into(), vec!["double".into(), "missing".into()]);
        }
        let mut r = Report::new("t");
        r.formulas = vec![reportcraft_model::FormulaField { name: "double".into(), expression: "[amount] * 2".into() }];
        r.report_footer = Band { height_mm: 45.0, elements: vec![chart], ..Band::default() };
        let filters = [Filter { field: "kind".into(), values: vec!["Sale".into()], range: None }];
        let doc = render_view(&r, &sales_and_rentals(), &Datasets::new(), &Params::new(), &Cancel::default(), &NoPictureFiles, &filters).unwrap();
        let items: Vec<Item> = doc.pages.into_iter().flat_map(|p| p.items).collect();
        let Some(ChartPart::Frame(frame)) = &items[0].chart else { panic!("no frame") };
        // Two series (the unknown field left out), a total of each per branch over the sales the
        // filter keeps: the filter on "kind" narrows the rows, it fades no series.
        assert_eq!((frame.series.as_slice(), frame.series_field.as_deref()), (["amount".to_owned(), "double".to_owned()].as_slice(), None));
        assert_eq!(frame.categories, ["Lyon", "Nice"]);
        assert_eq!(frame.totals, [[Some(12.0), Some(24.0)], [Some(-3.0), Some(-6.0)]]);
        assert!(frame.colours.iter().flatten().all(|c| chart::PALETTE.contains(&c.as_str())), "nothing faded: {:?}", frame.colours);
        // A legend of the fields, which picks nothing; bars pick their branch.
        let legend: Vec<&Item> = items.iter().filter(|i| i.text == "amount" || i.text == "double").collect();
        assert!(legend.len() == 2 && legend.iter().all(|i| i.pick.is_none()), "{legend:?}");
        let bars = rects(&items);
        assert!(bars.iter().filter(|(i, _)| i.pick.as_ref().is_some_and(|p| p.field == "branch")).count() == 4, "{bars:?}");
        // Stacked: the double on the amount, their sum over the stack.
        if let Content::Chart { stacked, .. } = &mut r.report_footer.elements[0].content {
            *stacked = true;
        }
        let stacked: Vec<Item> = layout(&r, &sales_and_rentals(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect();
        assert!(stacked.iter().any(|i| i.text == "48"), "Lyon: 16 + 32");
    }

    #[test]
    fn blank_values_are_named_in_charts_cross_tabs_and_slicers_and_a_click_on_one_keeps_the_blanks() {
        use reportcraft_model::ChartKind;
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let row = |b: Value, k: Value, a: f64| vec![b, k, Value::Number(a)];
        let text = |t: &str| Value::Text(t.into());
        // Blank branches: null, empty and spaces only; a blank kind for Paris.
        let set = RowSet {
            columns: vec![col("branch", FieldType::Text), col("kind", FieldType::Text), col("amount", FieldType::Number)],
            rows: vec![
                row(text("Lyon"), text("Sale"), 10.0),
                row(Value::Null, text("Rent"), 4.0),
                row(text("Paris"), Value::Null, 6.0),
                row(text(""), text("Sale"), 2.0),
                row(text("  "), text("Rent"), 1.0),
            ],
        };
        let slicer = Element {
            y_mm: 45.0,
            width_mm: 40.0,
            height_mm: 30.0,
            ..el(Content::Slicer { field: "branch".into(), label: None, display: reportcraft_model::SlicerDisplay::List })
        };
        let crosstab = Element {
            x_mm: 45.0,
            y_mm: 45.0,
            width_mm: 100.0,
            height_mm: 30.0,
            ..el(Content::Crosstab {
                rows: "branch".into(),
                columns: "kind".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                totals: false,
                more_values: Vec::new(),
            })
        };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 80.0, elements: vec![split_chart(ChartKind::Bar, false), slicer, crosstab], ..Band::default() };
        let view = |r: &Report, filters: &[Filter]| {
            render_view(r, &set, &Datasets::new(), &Params::new(), &Cancel::default(), &NoPictureFiles, filters)
                .unwrap()
                .pages
                .into_iter()
                .flat_map(|p| p.items)
                .collect::<Vec<_>>()
        };
        let items = view(&r, &[]);
        let named = |items: &[Item], word: &str| -> Vec<(String, String)> {
            items.iter().filter(|i| i.text == word).filter_map(|i| i.pick.as_ref().map(|p| (p.field.clone(), p.value.clone()))).collect()
        };
        // One "(blank)" per place it names something, each picking the blank value "": the chart's
        // category and legend entry, the slicer's line, the cross-tab's line and column headings.
        let blanks = named(&items, "(blank)");
        for (field, count) in [("branch", 3), ("kind", 2)] {
            assert_eq!(blanks.iter().filter(|(f, v)| f == field && v.is_empty()).count(), count, "{field}: {blanks:?}");
        }
        assert_eq!(blanks.len(), 5, "{blanks:?}");
        // The three blank branches are one category: 4 + 2 + 1 rows, 7 in total.
        let Some(ChartPart::Frame(frame)) = items.iter().find_map(|i| i.chart.clone().filter(|c| matches!(c, ChartPart::Frame(_)))) else {
            panic!("no chart frame")
        };
        assert_eq!(frame.categories, ["Lyon", "(blank)", "Paris"]);
        assert_eq!(frame.series, ["Sale", "Rent", "(blank)"]);
        assert_eq!(frame.totals[1], [Some(2.0), Some(5.0), None]);
        // The slicer's lines, then the cross-tab's line headings: the blank last in both.
        let lines: Vec<&str> = items
            .iter()
            .filter(|i| i.chart.is_none() && i.shape.is_none() && i.pick.as_ref().is_some_and(|p| p.field == "branch"))
            .map(|i| i.text.as_str())
            .collect();
        assert_eq!(lines, ["Lyon", "Paris", "(blank)", "Lyon", "Paris", "(blank)"]);
        // A click on "(blank)" keeps the null, empty and spaces-only rows, and ticks the blank line.
        let blank = [Filter { field: "branch".into(), values: vec![String::new()], range: None }];
        let rows_kept = filtered(&set, &blank).map(|s| s.rows.len());
        assert_eq!(rows_kept, Some(3));
        let kept = view(&r, &blank);
        // The chart (of the report's footer) highlights it: Lyon and Paris faded, the blank not.
        let Some(ChartPart::Frame(frame)) = kept.iter().find_map(|i| i.chart.clone().filter(|c| matches!(c, ChartPart::Frame(_)))) else {
            panic!("no chart frame")
        };
        assert!(frame.colours[1][0] == chart::PALETTE[0] && frame.colours[0][0] != chart::PALETTE[0], "{:?}", frame.colours);
        let ticked: Vec<&str> = kept
            .iter()
            .filter(|i| i.chart.is_none() && matches!(&i.shape, Some(Shape::Rect { fill: Some(_), .. })))
            .filter_map(|i| i.pick.as_ref().map(|p| p.value.as_str()))
            .collect();
        assert_eq!(ticked, [""]);
        // In French, "(vide)".
        r.locale = "fr".into();
        assert_eq!(named(&view(&r, &[]), "(vide)").len(), 5);
    }

    /// Sales and rentals by branch: Lyon has both, Paris rentals only, Nice a sale below zero.
    fn sales_and_rentals() -> RowSet {
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let row = |b: &str, k: &str, a: f64| vec![Value::Text(b.into()), Value::Text(k.into()), Value::Number(a)];
        RowSet {
            columns: vec![col("branch", FieldType::Text), col("kind", FieldType::Text), col("amount", FieldType::Number)],
            rows: vec![
                row("Lyon", "Sale", 10.0),
                row("Lyon", "Rent", 4.0),
                row("Paris", "Rent", 6.0),
                row("Lyon", "Sale", 2.0),
                row("Nice", "Sale", -3.0),
            ],
        }
    }

    /// A chart of the amount by branch, split by kind, 90 × 40 mm with no title.
    fn split_chart(kind: reportcraft_model::ChartKind, stacked: bool) -> Element {
        Element {
            width_mm: 90.0,
            height_mm: 40.0,
            ..el(Content::Chart {
                chart: kind,
                category: "branch".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                title: None,
                axis: false,
                hide_values: false,
                series: Some("kind".into()),
                stacked,
                percent: false,
                more_values: Vec::new(),
                legend: None,
                line: None,
                x: None,
            })
        }
    }

    fn rects(items: &[Item]) -> Vec<(&Item, String)> {
        items
            .iter()
            .filter_map(|i| match &i.shape {
                Some(Shape::Rect { fill: Some(f), .. }) => Some((i, f.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_chart_frame_holds_its_totals_for_writers_that_make_their_own() {
        use reportcraft_model::ChartKind;
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 45.0, elements: vec![split_chart(ChartKind::Bar, true)], ..Band::default() };
        let items = |r: &Report| layout(r, &sales_and_rentals(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect::<Vec<_>>();
        let bars = items(&r);
        // The frame first, over the chart's whole box, with no text and no shape; then the items
        // drawing the chart, and only them.
        let Some(ChartPart::Frame(frame)) = &bars[0].chart else { panic!("no frame: {:?}", bars[0]) };
        assert!(bars[0].text.is_empty() && bars[0].shape.is_none());
        assert_eq!((bars[0].width_mm, bars[0].height_mm), (90.0, 40.0));
        assert!(bars[1..].iter().all(|i| i.chart == Some(ChartPart::Drawn) && i.y_mm >= bars[0].y_mm));
        assert_eq!(frame.categories, ["Lyon", "Paris", "Nice"]);
        assert_eq!((frame.series_field.as_deref(), frame.series.as_slice()), (Some("kind"), ["Sale".to_owned(), "Rent".to_owned()].as_slice()));
        assert_eq!(frame.totals, [vec![Some(12.0), Some(4.0)], vec![None, Some(6.0)], vec![Some(-3.0), None]], "None where no row has both");
        assert!(frame.colours.iter().all(|c| c == &[chart::PALETTE[0], chart::PALETTE[1]]), "each series in its colour");
        assert!(frame.stacked && frame.values && !frame.axis);
        // A pie: one unnamed series, the totals above zero only (as the wedges), each in its colour.
        r.report_footer.elements = vec![split_chart(ChartKind::Pie, false)];
        let pie = items(&r);
        let Some(ChartPart::Frame(frame)) = &pie[0].chart else { panic!("no frame: {:?}", pie[0]) };
        assert_eq!(
            (frame.categories.as_slice(), frame.series.as_slice()),
            (["Lyon".to_owned(), "Paris".to_owned()].as_slice(), [String::new()].as_slice())
        );
        assert_eq!(frame.series_field, None, "pies have no series");
        assert_eq!(frame.totals, [vec![Some(16.0)], vec![Some(6.0)]]);
        assert_eq!(frame.colours, [vec![chart::PALETTE[0].to_owned()], vec![chart::PALETTE[1].to_owned()]]);
    }

    #[test]
    fn series_split_each_category_into_bars_side_by_side_under_a_legend() {
        use reportcraft_model::ChartKind;
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 45.0, elements: vec![split_chart(ChartKind::Bar, false)], ..Band::default() };
        let items: Vec<Item> = layout(&r, &sales_and_rentals(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect();
        let (sale, rent) = (chart::PALETTE[0], chart::PALETTE[1]);
        // The legend first: a swatch and the name of each series, in the order they first appear;
        // a click on one filters on its series.
        let all = rects(&items);
        let (legend, bars) = all.split_at(2);
        assert_eq!(legend.iter().map(|(_, f)| f.as_str()).collect::<Vec<_>>(), [sale, rent]);
        let names: Vec<(&str, Option<&Pick>)> =
            items.iter().filter(|i| i.text == "Sale" || i.text == "Rent").map(|i| (i.text.as_str(), i.pick.as_ref())).collect();
        assert_eq!(names.len(), 2);
        assert!(names.iter().all(|(t, p)| p.is_some_and(|p| p.field == "kind" && p.value == *t)), "{names:?}");
        assert!(legend[1].0.x_mm > legend[0].0.x_mm && (legend[1].0.y_mm - legend[0].0.y_mm).abs() < 1e-9, "side by side");
        // Then a bar per total, in its series' colour: Lyon's sale and rental, Paris's rental in the
        // rental's place (no sale there), Nice's sale below zero.
        assert_eq!(bars.iter().map(|(_, f)| f.as_str()).collect::<Vec<_>>(), [sale, rent, rent, sale]);
        let x0 =
            items.iter().find(|i| matches!(&i.shape, Some(Shape::Line { thickness_mm, .. }) if (*thickness_mm - 0.2).abs() < 1e-9)).unwrap().x_mm;
        // Slots of 30 mm, bars 70 % of a slot shared by two: 10.5 mm each.
        let at: Vec<(f64, f64)> = bars.iter().map(|(b, _)| (b.x_mm - x0, b.width_mm)).collect();
        for ((x, w), want) in at.iter().zip([4.5, 15.0, 45.0, 64.5]) {
            assert!((x - want).abs() < 1e-9 && (w - 10.5).abs() < 1e-9, "{at:?}");
        }
        let h: Vec<f64> = bars.iter().map(|(b, _)| b.height_mm).collect();
        assert!((h[0] / h[1] - 3.0).abs() < 1e-9 && (h[2] / h[1] - 1.5).abs() < 1e-9 && (h[3] / h[1] - 0.75).abs() < 1e-9, "{h:?}");
        // Each total over (or under) its own bar; bars pick their category.
        let texts: Vec<&str> = items.iter().filter(|i| i.shape.is_none() && i.chart == Some(ChartPart::Drawn)).map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["Sale", "Rent", "12", "4", "Lyon", "6", "Paris", "-3", "Nice"]);
        assert!(bars.iter().all(|(b, _)| b.pick.as_ref().is_some_and(|p| p.field == "branch")));
        // Nice's total under its bar, clear of the names below.
        let (minus, nice) = (items.iter().find(|i| i.text == "-3").unwrap(), items.iter().find(|i| i.text == "Nice").unwrap());
        assert!(minus.y_mm + minus.height_mm <= nice.y_mm + 1e-9, "{} + {} > {}", minus.y_mm, minus.height_mm, nice.y_mm);
    }

    #[test]
    fn stacked_series_build_one_bar_per_category_with_their_totals_inside() {
        use reportcraft_model::{ChartKind, Color};
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 45.0, elements: vec![split_chart(ChartKind::Bar, true)], ..Band::default() };
        let items: Vec<Item> = layout(&r, &sales_and_rentals(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect();
        let all = rects(&items);
        let bars = &all[2..];
        let base = items.iter().find(|i| matches!(&i.shape, Some(Shape::Line { thickness_mm, .. }) if (*thickness_mm - 0.2).abs() < 1e-9)).unwrap();
        // Lyon: the sale from zero up to 12, the rental on it up to 16; Paris's rental; Nice's sale down.
        let (lyon_sale, lyon_rent, nice) = (bars[0].0, bars[1].0, bars[3].0);
        assert!((lyon_sale.y_mm + lyon_sale.height_mm - base.y_mm).abs() < 1e-9, "on the baseline");
        assert!((lyon_rent.y_mm + lyon_rent.height_mm - lyon_sale.y_mm).abs() < 1e-9, "on the sale");
        assert!((lyon_sale.height_mm / lyon_rent.height_mm - 3.0).abs() < 1e-9);
        assert!((nice.y_mm - base.y_mm).abs() < 1e-9 && (nice.height_mm / lyon_rent.height_mm - 0.75).abs() < 1e-9, "Nice hangs from zero");
        assert!((lyon_sale.x_mm - lyon_rent.x_mm).abs() < 1e-9 && (lyon_sale.width_mm - 21.0).abs() < 1e-9, "one bar, 70 % of its slot");
        // The plot reaches from -3 to 16: 19 units over 40 − 4.5 (legend) − 4 − 4 (names) − 4
        // (room for the total under Nice's stack) = 23.5 mm.
        assert!((lyon_rent.height_mm - 4.0 / 19.0 * 23.5).abs() < 1e-9, "{}", lyon_rent.height_mm);
        // The totals inside their parts, centred, in white.
        let inside: Vec<&Item> = items.iter().filter(|i| i.style.color == Some(Color(255, 255, 255))).collect();
        assert_eq!(inside.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), ["12", "4", "6", "-3"]);
        assert!((inside[1].y_mm + inside[1].height_mm / 2.0 - (lyon_rent.y_mm + lyon_rent.height_mm / 2.0)).abs() < 1e-9);
        // Each stack's total over it, or under it below zero, across its category's slot.
        let totals: Vec<&Item> =
            items.iter().filter(|i| i.shape.is_none() && i.style.color.is_none() && (i.style.size_pt - 6.5).abs() < 1e-9).collect();
        assert_eq!(totals.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), ["16", "6", "-3"]);
        assert!(totals[0].y_mm + totals[0].height_mm <= lyon_rent.y_mm + 1e-9 && (totals[0].width_mm - 30.0).abs() < 1e-9, "over Lyon's stack");
        assert!(totals[2].y_mm >= nice.y_mm + nice.height_mm - 1e-9, "under Nice's");
        assert!(totals.iter().all(|t| t.pick.as_ref().is_some_and(|p| p.field == "branch")), "a click on a total filters on its category");
    }

    #[test]
    fn bars_stacked_to_100_percent_show_each_part_as_its_share() {
        use reportcraft_model::{ChartKind, Color};
        let mut chart = split_chart(ChartKind::Bar, true);
        if let Content::Chart { percent, axis, .. } = &mut chart.content {
            (*percent, *axis) = (true, true);
        }
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 45.0, elements: vec![chart], ..Band::default() };
        let doc = layout(&r, &sales_and_rentals(), &Params::new()).unwrap();
        let items: Vec<Item> = doc.pages.into_iter().flat_map(|p| p.items).collect();
        let bars = &rects(&items)[2..];
        // Lyon: 12 and 4 as 75 % and 25 %; Paris's rental and Nice's sale (below zero) as 100 %.
        let (lyon_sale, lyon_rent, paris, nice) = (bars[0].0, bars[1].0, bars[2].0, bars[3].0);
        assert!((lyon_sale.height_mm / lyon_rent.height_mm - 3.0).abs() < 1e-9);
        assert!((lyon_sale.height_mm + lyon_rent.height_mm - paris.height_mm).abs() < 1e-9 && (paris.height_mm - nice.height_mm).abs() < 1e-9);
        let inside: Vec<&str> = items.iter().filter(|i| i.style.color == Some(Color(255, 255, 255))).map(|i| i.text.as_str()).collect();
        assert_eq!(inside, ["75%", "25%", "100%", "-100%"]);
        // A scale of shares, and no total over the bars (each would be 100 %).
        let scale: Vec<&str> = items.iter().filter(|i| i.style.align == reportcraft_model::Align::Right).map(|i| i.text.as_str()).collect();
        assert_eq!(scale.first(), Some(&"-100%"));
        assert_eq!(scale.last(), Some(&"100%"));
        assert!(!items.iter().any(|i| i.text == "16"), "no stack totals");
        // The frame keeps the totals themselves: a spreadsheet works the shares out.
        let Some(ChartPart::Frame(frame)) = &items[0].chart else { panic!("no frame") };
        assert!(frame.percent && frame.totals[0] == [Some(12.0), Some(4.0)]);
    }

    #[test]
    fn a_line_per_series_breaks_where_a_category_has_no_total() {
        use reportcraft_model::ChartKind;
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 45.0, elements: vec![split_chart(ChartKind::Line, false)], ..Band::default() };
        let items: Vec<Item> = layout(&r, &sales_and_rentals(), &Params::new()).unwrap().pages.into_iter().flat_map(|p| p.items).collect();
        // The plot's items (the legend's, a stroke through a point for each line, pick a series).
        let plot: Vec<&Item> = items.iter().filter(|i| i.pick.as_ref().is_none_or(|p| p.field != "kind")).collect();
        let legend = items.iter().filter(|i| i.pick.as_ref().is_some_and(|p| p.field == "kind"));
        assert_eq!(legend.filter(|i| matches!(i.shape, Some(Shape::Line { .. }))).count(), 2, "a line's legend entry is a stroke");
        // Sales: Lyon, then nothing in Paris, then Nice: no segment. Rentals: Lyon to Paris.
        let segments: Vec<&&Item> =
            plot.iter().filter(|i| matches!(&i.shape, Some(Shape::Line { thickness_mm, .. }) if *thickness_mm > 0.3)).collect();
        assert_eq!(segments.len(), 1);
        assert!(matches!(&segments[0].shape, Some(Shape::Line { color, .. }) if color == chart::PALETTE[1]));
        assert!(segments[0].pick.is_none(), "a segment belongs to two categories");
        let markers = plot.iter().filter(|i| matches!(i.shape, Some(Shape::Rect { .. })) && (i.width_mm - 1.2).abs() < 1e-9).count();
        assert_eq!(markers, 4);
    }

    #[test]
    fn a_filter_on_a_chart_series_fades_the_other_series_and_keeps_them_listed() {
        use reportcraft_model::ChartKind;
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 45.0, elements: vec![split_chart(ChartKind::Bar, false)], ..Band::default() };
        let rents = [Filter { field: "kind".into(), values: vec!["Rent".into()], range: None }];
        let items: Vec<Item> = render_view(&r, &sales_and_rentals(), &Datasets::new(), &Params::new(), &Cancel::default(), &NoPictureFiles, &rents)
            .unwrap()
            .pages
            .into_iter()
            .flat_map(|p| p.items)
            .collect();
        let fills: Vec<String> = rects(&items).into_iter().map(|(_, f)| f).collect();
        let (sale, rent) = (chart::PALETTE[0].to_owned(), chart::PALETTE[1].to_owned());
        // The legend's sale swatch and both sales faded; every bar still there.
        assert_eq!(fills.len(), 6);
        assert!(fills[0] != sale && fills[1] == rent, "{fills:?}");
        assert_eq!(fills[2..].iter().map(|f| f == &rent || f == &sale).collect::<Vec<_>>(), [false, true, true, false], "{fills:?}");
        // With a filter on the branch too, both fade: Lyon's rental is the only part kept.
        let both = [rents[0].clone(), Filter { field: "branch".into(), values: vec!["Lyon".into()], range: None }];
        let items: Vec<Item> = render_view(&r, &sales_and_rentals(), &Datasets::new(), &Params::new(), &Cancel::default(), &NoPictureFiles, &both)
            .unwrap()
            .pages
            .into_iter()
            .flat_map(|p| p.items)
            .collect();
        let kept: Vec<bool> = rects(&items).into_iter().skip(2).map(|(_, f)| chart::PALETTE.contains(&f.as_str())).collect();
        assert_eq!(kept, [false, true, false, false]);
    }

    #[test]
    fn the_report_chart_a_filter_is_picked_from_fades_the_other_categories() {
        use reportcraft_model::ChartKind;
        let chart = |kind| Element {
            width_mm: 100.0,
            height_mm: 40.0,
            ..el(Content::Chart {
                chart: kind,
                category: "branch".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                title: None,
                axis: false,
                hide_values: false,
                series: None,
                stacked: false,
                percent: false,
                more_values: Vec::new(),
                legend: None,
                line: None,
                x: None,
            })
        };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 45.0, elements: vec![chart(ChartKind::Bar)], ..Band::default() };
        let paris = [Filter { field: "branch".into(), values: vec!["Paris".into()], range: None }];
        let view = |r: &Report, filters: &[Filter]| {
            render_view(r, &rows(), &Datasets::new(), &Params::new(), &Cancel::default(), &NoPictureFiles, filters)
                .unwrap()
                .pages
                .into_iter()
                .flat_map(|p| p.items)
                .collect::<Vec<_>>()
        };
        let fill = |items: &[Item], branch: &str| {
            items.iter().find_map(|i| match &i.shape {
                Some(Shape::Rect { fill: Some(f), .. } | Shape::Polygon { fill: f, .. }) if i.pick.as_ref().is_some_and(|p| p.value == branch) => {
                    Some(f.clone())
                }
                _ => None,
            })
        };
        // Both bars, Lyon's total as without the filter (12.5), its colour washed out.
        let bars = view(&r, &paris);
        assert!(texts_of(&bars).contains(&"12.5") && texts_of(&bars).contains(&"5"), "{:?}", texts_of(&bars));
        assert_eq!(fill(&bars, "Paris").as_deref(), Some(chart::PALETTE[0]));
        assert_eq!(fill(&bars, "Lyon").as_deref(), Some("#c4d4e5"));
        // A pie fades its wedge (and legend swatch) the same way.
        r.report_footer.elements = vec![chart(ChartKind::Pie)];
        let pie = view(&r, &paris);
        assert!(fill(&pie, "Lyon").is_some_and(|f| f != chart::PALETTE[0]), "{:?}", fill(&pie, "Lyon"));
        // A filter on another field narrows the chart's rows as before, nothing faded.
        let small = [Filter { field: "amount".into(), values: vec!["10".into(), "5".into()], range: None }];
        r.report_footer.elements = vec![chart(ChartKind::Bar)];
        let narrowed = view(&r, &small);
        assert!(texts_of(&narrowed).contains(&"10") && !texts_of(&narrowed).contains(&"12.5"));
        assert_eq!(fill(&narrowed, "Lyon").as_deref(), Some(chart::PALETTE[0]));
        // A chart in a group footer charts its group's rows: Paris only, not highlighted.
        r.report_footer = Band::default();
        r.groups.push(reportcraft_model::Group {
            field: "branch".into(),
            footer: Band { height_mm: 45.0, elements: vec![chart(ChartKind::Bar)], ..Band::default() },
            header: Band::default(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            restart_page_numbers: false,
            min_rows: None,
        });
        let grouped = view(&r, &paris);
        assert!(fill(&grouped, "Lyon").is_none() && fill(&grouped, "Paris").is_some());
    }

    fn texts_of(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.text.as_str()).filter(|t| !t.is_empty()).collect()
    }

    #[test]
    fn a_crosstab_that_grows_goes_on_to_the_next_pages_and_ends_with_its_totals_and_what_follows() {
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let data = |customers: usize| RowSet {
            columns: vec![col("customer", FieldType::Text), col("month", FieldType::Text), col("amount", FieldType::Number)],
            rows: (1..=customers).map(|c| vec![Value::Text(format!("C{c:05}")), Value::Text("01".into()), Value::Number(1.0)]).collect(),
        };
        let cross = Element {
            width_mm: 100.0,
            height_mm: 20.0,
            can_grow: true,
            ..el(Content::Crosstab {
                rows: "customer".into(),
                columns: "month".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                totals: true,
                more_values: Vec::new(),
            })
        };
        // A note beside the cross-tab stays at the band's top; one 2 mm below it follows its end.
        let beside = Element { x_mm: 110.0, ..el(Content::Text { text: "beside".into() }) };
        let below = Element { y_mm: 22.0, ..el(Content::Text { text: "below".into() }) };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 30.0, elements: vec![cross.clone(), beside, below], ..Band::default() };
        let pages = |r: &Report, n| layout(r, &data(n), &Params::new()).unwrap().pages;
        let customers = |page: &Page| page.items.iter().filter(|i| i.text.starts_with('C')).map(|i| i.text.clone()).collect::<Vec<_>>();
        let find = |page: &Page, t: &str, align: Align| page.items.iter().find(|i| i.text == t && i.style.align == align).map(|i| i.y_mm);
        let many = pages(&r, 200);
        assert!(many.len() >= 4, "{}", many.len());
        // Every customer once, in order, and each page starts with the column headings.
        let all: Vec<String> = many.iter().flat_map(customers).collect();
        assert_eq!(all, (1..=200).map(|c| format!("C{c:05}")).collect::<Vec<_>>());
        for page in &many {
            let (Some(heading), Some(first)) = (find(page, "01", Align::Right), page.items.iter().find(|i| i.text.starts_with('C'))) else {
                panic!("{page:?}")
            };
            assert!(heading < first.y_mm, "the headings come first on every page");
        }
        assert_eq!(find(&many[0], "beside", Align::Left), Some(15.0), "beside the cross-tab, at the band's top");
        // The totals line after the last customer, the note 2 mm below the cross-tab's end.
        let last = many.last().unwrap();
        let (Some(c200), Some(totals), Some(note)) =
            (find(last, "C00200", Align::Left), find(last, "Total", Align::Left), find(last, "below", Align::Left))
        else {
            panic!()
        };
        let line = 10.0 * 1.2 * 25.4 / 72.0 + 1.0;
        assert!((totals - c200 - line).abs() < 1e-9 && (note - (totals - 0.5 + line + 2.0)).abs() < 1e-9, "{c200} {totals} {note}");
        assert!(many.iter().take(many.len() - 1).all(|p| find(p, "Total", Align::Left).is_none() && find(p, "below", Align::Left).is_none()));
        // As many customers as fill the first page: the last goes on with the totals line.
        let k = customers(&many[0]).len();
        let tight = pages(&r, k);
        assert_eq!((customers(&tight[0]).len(), customers(&tight[1])), (k - 1, vec![format!("C{k:05}")]));
        assert!(find(&tight[1], "Total", Align::Left).is_some());
        // Past 10,000 lines, the rest are counted.
        let most = pages(&r, crosstab::MAX_GROWN_LINES + 3);
        let end = most.last().unwrap();
        assert!(end.items.iter().any(|i| i.text == "… +3") && find(end, "Total", Align::Left).is_some());
        assert_eq!(most.iter().flat_map(customers).count(), crosstab::MAX_GROWN_LINES);
        // Hidden, it draws nothing and the band keeps its place; without "can grow", it fits its box.
        r.report_footer.elements[0].visible_if = Some("1 = 0".into());
        let hidden = pages(&r, 200);
        assert_eq!((hidden.len(), customers(&hidden[0]).len()), (1, 0));
        assert_eq!(find(&hidden[0], "below", Align::Left), Some(37.0));
        r.report_footer.elements[0] = Element { can_grow: false, ..cross };
        let fitted = pages(&r, 200);
        assert_eq!(fitted.len(), 1);
        assert!(fitted[0].items.iter().any(|i| i.text.starts_with("… +")));
    }

    #[test]
    fn crosstab_cells_hold_several_totals_one_under_the_other_each_named_and_in_its_format() {
        use reportcraft_model::{ChartValue, Format};
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let rows = [("Lyon", "01", 10.0, 2.0), ("Lyon", "02", 5.0, 4.0), ("Paris", "01", 2.0, 1.0), ("Lyon", "01", 1.0, 3.0)];
        let data = RowSet {
            columns: vec![
                col("branch", FieldType::Text),
                col("month", FieldType::Text),
                col("amount", FieldType::Number),
                col("days", FieldType::Number),
            ],
            rows: rows
                .iter()
                .map(|(b, m, a, d)| vec![Value::Text((*b).into()), Value::Text((*m).into()), Value::Number(*a), Value::Number(*d)])
                .collect(),
        };
        let one = Format::Number { decimals: 1, grouping: true };
        let more = vec![
            ChartValue { value: "amount".into(), function: Some(AggregateFn::Count), format: None },
            ChartValue { value: "days".into(), function: Some(AggregateFn::Avg), format: Some(one.clone()) },
            ChartValue { value: "nowhere".into(), function: None, format: None },
        ];
        let cross = |height: f64, more_values: Vec<ChartValue>| Element {
            width_mm: 150.0,
            height_mm: height,
            format: Some(Format::Number { decimals: 0, grouping: true }),
            ..el(Content::Crosstab {
                rows: "branch".into(),
                columns: "month".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                totals: true,
                more_values,
            })
        };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 70.0, elements: vec![cross(60.0, more.clone())], ..Band::default() };
        let doc = layout(&r, &data, &Params::new()).unwrap();
        let items = &doc.pages[0].items;
        let shown: Vec<&str> = items.iter().filter(|i| i.shape.is_none()).map(|i| i.text.as_str()).collect();
        let (sum, count, avg) = ("amount", "amount (count)", "days (average)");
        #[rustfmt::skip]
        let expected = [
            "01", "02", "Total",
            "Lyon", sum, "11", "5", "16", count, "2", "1", "3", avg, "2.5", "4.0", "3.0",
            "Paris", sum, "2", "2", count, "1", "1", avg, "1.0", "1.0",
            "Total", sum, "13", "5", "18", count, "3", "1", "4", avg, "2.0", "4.0", "2.5",
        ];
        assert_eq!(shown, expected, "an unknown field's value is left out");
        // Each total on a text line of its own, under its line's first; a light rule between lines.
        let line = 10.0 * 1.2 * 25.4 / 72.0 + 1.0;
        let y = |t: &str, k: usize| items.iter().filter(|i| i.text == t).nth(k).map(|i| i.y_mm);
        let (Some(lyon), Some(paris), Some(lyon_avg)) = (y("Lyon", 0), y("Paris", 0), y(avg, 0)) else { panic!("{shown:?}") };
        assert!((lyon_avg - lyon - 2.0 * line).abs() < 1e-9 && (paris - lyon - 3.0 * line).abs() < 1e-9);
        let light: Vec<f64> =
            items.iter().filter(|i| matches!(&i.shape, Some(Shape::Line { color, .. }) if color == "#cccccc")).map(|i| i.y_mm).collect();
        assert_eq!(light, [paris - 0.5]);
        // Numbers stay numbers, each in its format: counts as whole numbers.
        let cell = |t: &str| items.iter().find(|i| i.text == t).and_then(|i| i.cell.clone());
        assert_eq!(cell("2.5").map(|c| (c.value, c.format)), Some((Value::Number(2.5), Some(one))));
        let counts: Vec<_> =
            items.iter().filter(|i| (i.y_mm - lyon - line).abs() < 1e-9 && i.cell.is_some()).filter_map(|i| i.cell.clone()).collect();
        assert_eq!(counts.iter().map(|c| (c.value.clone(), c.format.clone())).collect::<Vec<_>>(), [2, 1, 3].map(|n| (Value::Int(n), None)));
        // Its names fit in a column before the cells, which start after the vertical rule.
        let rule =
            items.iter().filter(|i| matches!(i.shape, Some(Shape::Line { .. })) && i.width_mm == 0.0).map(|i| i.x_mm).fold(f64::INFINITY, f64::min);
        let name = items.iter().find(|i| i.text == avg).map(|i| (i.x_mm, i.width_mm));
        assert!(name.is_some_and(|(x, w)| x > 15.0 + 45.0 && x + w < rule && measure::width_mm(avg, 10.0, false) <= w + 1e-9), "{name:?} {rule}");
        // Too short for both lines: the second is counted, and its three totals don't split.
        r.report_footer.elements = vec![cross(42.0, more.clone())];
        let short = layout(&r, &data, &Params::new()).unwrap();
        let texts: Vec<&str> = short.pages[0].items.iter().filter(|i| i.shape.is_none()).map(|i| i.text.as_str()).collect();
        assert!(texts.contains(&"… +1") && !texts.contains(&"Paris") && texts.iter().filter(|t| **t == count).count() == 2, "{texts:?}");
        // A single value: no names, as before.
        r.report_footer.elements = vec![cross(60.0, Vec::new())];
        let single = layout(&r, &data, &Params::new()).unwrap();
        assert!(!single.pages[0].items.iter().any(|i| i.text == sum));
    }

    #[test]
    fn a_crosstab_that_grows_keeps_each_line_s_totals_together_on_a_page() {
        use reportcraft_model::ChartValue;
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let data = RowSet {
            columns: vec![col("customer", FieldType::Text), col("month", FieldType::Text), col("amount", FieldType::Number)],
            rows: (1..=150).map(|c| vec![Value::Text(format!("C{c:05}")), Value::Text("01".into()), Value::Number(1.0)]).collect(),
        };
        let more = ["min", "max"].map(|_| ChartValue { value: "amount".into(), function: Some(AggregateFn::Max), format: None }).to_vec();
        let cross = Element {
            width_mm: 100.0,
            height_mm: 20.0,
            can_grow: true,
            ..el(Content::Crosstab {
                rows: "customer".into(),
                columns: "month".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                totals: true,
                more_values: more,
            })
        };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 30.0, elements: vec![cross], ..Band::default() };
        let pages = layout(&r, &data, &Params::new()).unwrap().pages;
        assert!(pages.len() >= 3, "{}", pages.len());
        let mut all = Vec::new();
        for (p, page) in pages.iter().enumerate() {
            let customers: Vec<&Item> = page.items.iter().filter(|i| i.text.starts_with('C')).collect();
            let names = page.items.iter().filter(|i| i.text == "amount (max)").count();
            let totals = usize::from(p + 1 == pages.len());
            assert_eq!(names, 2 * (customers.len() + totals), "page {p}: each line's three totals on its page");
            all.extend(customers.iter().map(|i| i.text.clone()));
        }
        assert_eq!(all, (1..=150).map(|c| format!("C{c:05}")).collect::<Vec<_>>());
    }

    #[test]
    fn crosstabs_total_each_cell_line_and_column() {
        let col = |n: &str, t| reportcraft_core::Column { name: n.into(), field_type: t };
        let data = RowSet {
            columns: vec![col("branch", FieldType::Text), col("month", FieldType::Text), col("amount", FieldType::Number)],
            rows: [("Lyon", "01", 10.0), ("Lyon", "02", 5.0), ("Paris", "01", 2.0), ("Lyon", "01", 1.0)]
                .iter()
                .map(|(b, m, a)| vec![Value::Text((*b).into()), Value::Text((*m).into()), Value::Number(*a)])
                .collect(),
        };
        let cross = |height: f64| Element {
            width_mm: 100.0,
            height_mm: height,
            ..el(Content::Crosstab {
                rows: "branch".into(),
                columns: "month".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                totals: true,
                more_values: Vec::new(),
            })
        };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 40.0, elements: vec![cross(30.0)], ..Band::default() };
        let doc = layout(&r, &data, &Params::new()).unwrap();
        let shown: Vec<&str> = doc.pages[0].items.iter().filter(|i| i.shape.is_none()).map(|i| i.text.as_str()).collect();
        assert_eq!(shown, ["01", "02", "Total", "Lyon", "11", "5", "16", "Paris", "2", "2", "Total", "13", "5", "18"]);
        let cell = doc.pages[0].items.iter().find(|i| i.text == "11").and_then(|i| i.cell.clone());
        assert_eq!(cell.map(|c| c.value), Some(Value::Number(11.0)), "cells keep their number for spreadsheets");
        // Too short for every line: the last one says how many are left out.
        r.report_footer.elements = vec![cross(17.0)];
        let short = layout(&r, &data, &Params::new()).unwrap();
        assert!(short.pages[0].items.iter().any(|i| i.text == "… +2"), "{:?}", texts(&short));
    }

    #[test]
    fn colour_formulas_colour_each_row() {
        let mut r = Report::new("t");
        let red = reportcraft_model::Color(0xcc, 0, 0);
        let style = TextStyle { background: Some(reportcraft_model::Color(0xee, 0xee, 0xee)), ..TextStyle::default() };
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![Element {
                style,
                color_formula: Some("IF([amount] < 5, \"#c00\", \"not a colour\")".into()),
                ..el(Content::Field { field: "amount".into() })
            }],
            ..Band::default()
        };
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        let colours: Vec<_> = doc.pages.iter().flat_map(|p| &p.items).map(|i| (i.text.clone(), i.style.color, i.style.background)).collect();
        let grey = style.background;
        assert_eq!(colours, [("10".into(), None, grey), ("5".into(), None, grey), ("2.5".into(), Some(red), grey)]);
    }

    #[test]
    fn bold_if_decides_the_weight_of_each_row() {
        let mut r = Report::new("t");
        let bold = TextStyle { bold: true, ..TextStyle::default() };
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![
                Element { bold_if: Some("[amount] >= 5".into()), ..el(Content::Field { field: "amount".into() }) },
                // Bold by its style, plain where the formula says so; a text result keeps the style.
                Element {
                    style: bold,
                    bold_if: Some("IF([amount] = 5, FALSE, \"keep\")".into()),
                    x_mm: 40.0,
                    ..el(Content::Field { field: "branch".into() })
                },
            ],
            ..Band::default()
        };
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        let weights: Vec<(f64, bool)> = doc.pages.iter().flat_map(|p| &p.items).map(|i| (i.x_mm, i.style.bold)).collect();
        let left = weights.iter().filter(|w| w.0 < 40.0).map(|w| w.1).collect::<Vec<_>>();
        let right = weights.iter().filter(|w| w.0 >= 40.0).map(|w| w.1).collect::<Vec<_>>();
        assert_eq!(left, [true, true, false]);
        assert_eq!(right, [true, false, true]);
        let texts: Vec<&str> = doc.pages.iter().flat_map(|p| &p.items).filter(|i| i.x_mm >= 40.0).map(|i| i.text.as_str()).collect();
        assert_eq!(texts, ["Lyon", "Paris", "Lyon"]);
    }

    #[test]
    fn grown_text_is_measured_with_the_weight_bold_if_gives() {
        let text = "Scaffold tower with outriggers";
        // A box the plain text just fits and the bold text doesn't.
        let width = measure::width_mm(text, 10.0, false) * 1.06;
        assert!(measure::width_mm(text, 10.0, true) > width, "bold is wider");
        let mut r = Report::new("t");
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![Element {
                width_mm: width,
                can_grow: true,
                bold_if: Some("[n] = 1".into()),
                ..el(Content::Field { field: "note".into() })
            }],
            ..Band::default()
        };
        let rows = RowSet {
            columns: vec![Column { name: "n".into(), field_type: FieldType::Integer }, Column { name: "note".into(), field_type: FieldType::Text }],
            rows: vec![vec![Value::Int(1), Value::Text(text.into())], vec![Value::Int(2), Value::Text(text.into())]],
        };
        let doc = layout(&r, &rows, &Params::new()).unwrap();
        let lines: Vec<(bool, String)> = doc.pages[0].items.iter().map(|i| (i.style.bold, i.text.clone())).collect();
        assert_eq!(lines.len(), 3, "two bold lines, then one plain: {lines:?}");
        assert!(lines[..2].iter().all(|l| l.0) && !lines[2].0, "{lines:?}");
        assert_eq!(lines[2].1, text);
    }

    #[test]
    fn a_formula_is_evaluated_before_it_is_placed() {
        let mut r = Report::new("t");
        r.formulas = vec![reportcraft_model::FormulaField { name: "double".into(), expression: "[amount] * 2".into() }];
        let v = evaluate_formula(&r, (&rows(), &Datasets::new()), &Params::new(), "[double] / SUM([double])", 2).unwrap();
        assert_eq!(v, [Value::Number(0.571428571428571), Value::Number(0.285714285714286)]);
        assert_eq!(
            evaluate_formula(&r, (&RowSet::default(), &Datasets::new()), &Params::new(), "SUM([x]) + 1", 5).unwrap(),
            [Value::Text("#NAME?".into())]
        );
        assert!(matches!(evaluate_formula(&r, (&rows(), &Datasets::new()), &Params::new(), "1 +", 5), Err(Error::Invalid(_))));
    }

    #[test]
    fn continuous_layout_is_one_page_without_breaks_or_footers() {
        let mut r = Report::new("t");
        r.page.height_mm = 60.0;
        r.page.columns = 2;
        r.page_header = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Text { text: "Amount".into() })],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        r.page_footer = Band {
            height_mm: 5.0,
            elements: vec![el(Content::PageNumber)],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let number = reportcraft_model::Format::Number { decimals: 1, grouping: true };
        r.detail = Band {
            height_mm: 15.0,
            elements: vec![Element { format: Some(number.clone()), ..el(Content::Field { field: "amount".into() }) }],
            page_break_before_if: None,
            visible_if: None,
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let doc = render_continuous(&r, &rows(), &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
        assert_eq!(doc.pages.len(), 1);
        assert_eq!(texts(&doc), ["Amount", "10.0", "5.0", "2.5"]);
        let first = doc.pages.first().and_then(|p| p.items.get(1)).unwrap();
        assert_eq!((first.x_mm, first.y_mm), (0.0, 5.0), "no margin, one column");
        assert_eq!(first.cell, Some(Cell { value: Value::Number(10.0), format: Some(number) }));
        assert!((doc.height_mm - 40.0).abs() < 1e-9, "down to the last item");
        assert_eq!(layout(&r, &rows(), &Params::new()).unwrap().pages.len(), 2, "paginated, for comparison");
    }

    #[test]
    fn conditions_hide_bands_and_elements_and_break_pages() {
        let cond = |c: &str| Some(c.to_owned());
        let mut r = Report::new("t");
        r.parameters = vec![reportcraft_model::Parameter::text("title", "", None)];
        r.page_header = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Text { text: "Header".into() })],
            visible_if: cond("PARAM(\"title\") <> \"\""),
            ..Band::default()
        };
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band {
                height_mm: 6.0,
                elements: vec![el(Content::Field { field: "branch".into() })],
                page_break_before_if: cond("[branch] = \"Paris\""),
                ..Band::default()
            },
            footer: Band {
                height_mm: 6.0,
                elements: vec![el(Content::Aggregate { function: AggregateFn::Sum, field: "amount".into() })],
                visible_if: cond("COUNT([amount]) > 1"),
                ..Band::default()
            },
            restart_page_numbers: false,
            min_rows: None,
        });
        let big = Element { visible_if: cond("[amount] > 6"), ..el(Content::Text { text: "big".into() }) };
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Field { field: "amount".into() }), big],
            visible_if: cond("[amount] >= 2.5"),
            ..Band::default()
        };
        // An error never hides data or breaks a page.
        r.report_footer = Band {
            height_mm: 6.0,
            elements: vec![el(Content::Text { text: "end".into() })],
            visible_if: cond("1/0"),
            page_break_before_if: cond("1/0"),
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: None,
            rows_per_page: None,
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let doc = layout(&r, &rows(), &Params::new()).unwrap();
        let pages: Vec<Vec<String>> = doc.pages.iter().map(|p| p.items.iter().map(|i| i.text.clone()).collect()).collect();
        assert_eq!(pages, [vec!["Lyon", "10", "big", "2.5", "12.5"], vec!["Paris", "5", "end"]]);
        let first = doc.pages.first().and_then(|p| p.items.first()).unwrap();
        assert!((first.y_mm - 15.0).abs() < 1e-9, "a hidden page header takes no room");
        let mut params = Params::new();
        params.insert("title".into(), "Q4".into());
        let doc = layout(&r, &rows(), &params).unwrap();
        assert_eq!(doc.pages.iter().filter(|p| p.items.iter().any(|i| i.text == "Header")).count(), 2, "shown when the parameter is given");
        // Hiding every detail row leaves the groups.
        r.detail.visible_if = cond("FALSE");
        assert_eq!(texts(&layout(&r, &rows(), &Params::new()).unwrap()), ["Lyon", "12.5", "Paris", "end"]);
    }

    #[test]
    fn text_that_can_grow_wraps_and_pushes_down_what_lies_below() {
        let mut r = Report::new("t");
        let at = |y: f64, content| Element { y_mm: y, ..el(content) };
        let note = Element { width_mm: 30.0, can_grow: true, ..at(0.0, Content::Field { field: "note".into() }) };
        let beside = Element { x_mm: 40.0, ..at(0.0, Content::Text { text: "beside".into() }) };
        let hidden = Element { visible_if: Some("[note] = \"\"".into()), ..at(5.0, Content::Text { text: "no note".into() }) };
        let blank = at(10.0, Content::Field { field: "blank".into() });
        r.detail = Band {
            height_mm: 20.0,
            elements: vec![note, beside, hidden, blank, at(15.0, Content::Text { text: "after".into() })],
            can_shrink: true,
            ..Band::default()
        };
        let col = |n: &str| Column { name: n.into(), field_type: FieldType::Text };
        let long = "Rental insurance premium\nBase: 5959.20 net rental value after discount";
        let rows = RowSet {
            columns: vec![col("note"), col("blank")],
            rows: vec![vec![Value::Text(long.into()), Value::Null], vec![Value::Text("short".into()), Value::Text("set".into())]],
        };
        let doc = layout(&r, &rows, &Params::new()).unwrap();
        let items = &doc.pages.first().unwrap().items;
        let y = |text: &str| items.iter().filter(|i| i.text == text).map(|i| i.y_mm).collect::<Vec<_>>();
        let top = y("beside")[0];
        let lines: Vec<&Item> = items.iter().filter(|i| i.width_mm == 30.0 && !i.text.is_empty() && i.y_mm < y("after")[0]).collect();
        assert!(lines.len() >= 4, "the note wraps: {lines:?}");
        assert_eq!(lines.first().map(|i| i.text.as_str()), Some("Rental insurance"));
        for line in &lines {
            assert!(measure::width_mm(&line.text, 10.0, false) <= 30.0, "{} fits", line.text);
        }
        let pitch = measure::line_mm(10.0);
        let grown = lines.len() as f64 * pitch;
        // The hidden line and the blank one close up; "after" follows the note's growth.
        assert!((y("after")[0] - (top + grown)).abs() < 1e-6, "after at {:?}, note {grown}", y("after"));
        assert!(y("no note").is_empty());
        // The second row starts below the first band, grown and shrunk: 20 - 5 - 5 + (grown - 5).
        let second = y("beside")[1];
        assert!((second - top - (grown + 5.0)).abs() < 1e-6, "second row at {second}");
        // Short text keeps its line, the field with a value its strip; hidden "no note" closes up.
        assert!((y("after")[1] - second - 10.0).abs() < 1e-6, "{:?}", y("after"));
        assert_eq!(y("set").len(), 1);
        // Without the options, the band keeps its height and the text its box.
        r.detail.can_shrink = false;
        r.detail.elements[0].can_grow = false;
        let doc = layout(&r, &rows, &Params::new()).unwrap();
        let items = &doc.pages.first().unwrap().items;
        let after: Vec<f64> = items.iter().filter(|i| i.text == "after").map(|i| i.y_mm).collect();
        assert!((after[1] - after[0] - 20.0).abs() < 1e-6);
        assert!(items.iter().any(|i| i.text == long));
    }

    #[test]
    fn breaks_after_bands_never_add_a_blank_page_and_labels_count_per_page() {
        let detail = |after: Option<&str>, rows_per_page: Option<u32>| Band {
            height_mm: 6.0,
            elements: vec![el(Content::Field { field: "branch".into() })],
            page_break_after_if: after.map(str::to_owned),
            rows_per_page,
            ..Band::default()
        };
        let pages = |r: &Report| layout(r, &rows(), &Params::new()).map(|d| d.pages.len()).unwrap_or(0);
        let mut r = Report::new("t");
        // After every row: a page each, none blank after the last.
        r.detail = detail(Some("TRUE"), None);
        assert_eq!(pages(&r), 3);
        // A blank, an error or FALSE never breaks; a number does unless it is 0.
        for (formula, expected) in [("[nothing]", 1), ("1/0", 1), ("[amount] > 6", 2), ("[amount] - 5", 2)] {
            r.detail = detail(Some(formula), None);
            assert_eq!(pages(&r), expected, "{formula}");
        }
        // A hidden band asks for nothing; the next shown one takes the break.
        r.detail = detail(Some("TRUE"), None);
        r.detail.visible_if = Some("[branch] = \"Lyon\"".into());
        r.report_footer = Band { height_mm: 6.0, elements: vec![el(Content::Text { text: "end".into() })], ..Band::default() };
        assert_eq!(pages(&r), 3, "Lyon, Lyon, then the footer");
        // Two rows a page; labels count as rows.
        r.detail = detail(None, Some(2));
        r.report_footer = Band::default();
        assert_eq!(pages(&r), 2);
        r.page.columns = 2;
        r.page.column_order = reportcraft_model::ColumnOrder::Across;
        let doc = layout(&r, &rows(), &Params::new()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(doc.pages.iter().map(|p| p.items.len()).collect::<Vec<_>>(), vec![2, 1]);
        r.detail = detail(Some("[branch] = \"Lyon\""), None);
        assert_eq!(pages(&r), 2, "a label asking for a new page ends the sheet");
    }

    #[test]
    fn page_ranges_pick_pages_in_order() {
        let doc = Document {
            title: "t".into(),
            width_mm: 10.0,
            height_mm: 10.0,
            margin_mm: 0.0,
            pages: (1..=6).map(|n| Page { items: vec![Item { text: n.to_string(), ..reportcraft_test_item() }] }).collect(),
            warnings: Vec::new(),
            locale: String::new(),
        };
        let picked = |spec: &str| select_pages(&doc, spec).map(|d| texts(&d).join(","));
        assert_eq!(picked("1-3, 5").unwrap(), "1,2,3,5");
        assert_eq!(picked("5,1,5").unwrap(), "1,5", "document order, each page once");
        assert_eq!(picked("5-").unwrap(), "5,6");
        assert_eq!(picked("-2").unwrap(), "1,2");
        assert_eq!(picked("4-99").unwrap(), "4,5,6", "past the end is ignored");
        assert!(picked("8-").unwrap_err().to_string().contains("none of the 6"));
        assert!(picked("9").unwrap_err().to_string().contains("none of the 6"));
        assert!(picked("3-1").unwrap_err().to_string().contains("ends before"));
        for bad in ["0", "a", "1-2-3", "", " , "] {
            assert!(picked(bad).is_err(), "{bad}");
        }
    }

    fn reportcraft_test_item() -> Item {
        Item {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 1.0,
            height_mm: 1.0,
            style: TextStyle::default(),
            text: String::new(),
            shape: None,
            cell: None,
            pick: None,
            chart: None,
            angle: None,
        }
    }

    #[test]
    fn unknown_group_field_is_an_error_and_empty_data_still_renders() {
        let mut r = Report::new("t");
        r.groups.push(Group {
            field: "nope".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band::default(),
            footer: Band::default(),
            restart_page_numbers: false,
            min_rows: None,
        });
        assert!(matches!(layout(&r, &rows(), &Params::new()), Err(Error::NotFound(_))));
        let doc = layout(&Report::new("t"), &RowSet::default(), &Params::new()).unwrap();
        assert_eq!(doc.pages.len(), 1);
    }

    /// A real PNG of `w` × `h` grey pixels.
    fn png(w: u32, h: u32) -> Vec<u8> {
        let n = usize::try_from(w * h * 4).unwrap();
        pixels::encode_png(&pixels::Rgba { width: w, height: h, pixels: vec![128; n] }).unwrap()
    }

    #[test]
    fn images_are_fitted_to_their_box_and_shared_between_pages() {
        let mut r = Report::new("t");
        r.page.height_mm = 40.0;
        r.page.margin_mm = 5.0;
        let logo = reportcraft_core::image::ImageData(png(10, 10).into());
        let image = |data: Option<&reportcraft_core::image::ImageData>, field: Option<&str>, fit| Element {
            width_mm: 40.0,
            height_mm: 20.0,
            ..el(Content::Image { data: data.cloned(), field: field.map(str::to_owned), fit, anchor: None })
        };
        r.page_header = Band { height_mm: 20.0, elements: vec![image(Some(&logo), None, ImageFit::Contain)], ..Band::default() };
        r.detail = Band { height_mm: 10.0, elements: vec![image(None, Some("pic"), ImageFit::Stretch)], ..Band::default() };
        let mut data = rows();
        data.columns.push(reportcraft_core::Column { name: "pic".into(), field_type: reportcraft_core::FieldType::Text });
        let wide = reportcraft_core::image::Picture::read(&png(4, 1)).unwrap().data_uri();
        for (i, row) in data.rows.iter_mut().enumerate() {
            // A data: URI, plain base64, and a value that isn't a picture (nothing drawn).
            row.push(Value::Text(match i {
                0 => wide.clone(),
                1 => reportcraft_core::base64::encode(&png(1, 2)),
                _ => "not a picture".into(),
            }));
        }
        let doc = layout(&r, &data, &Params::new()).unwrap();
        let images: Vec<(usize, &Item)> = doc
            .pages
            .iter()
            .enumerate()
            .flat_map(|(n, p)| p.items.iter().filter(|i| matches!(i.shape, Some(Shape::Image { .. }))).map(move |i| (n, i)))
            .collect();
        let geometry: Vec<(usize, [f64; 4])> = images.iter().map(|(n, i)| (*n, [i.x_mm, i.y_mm, i.width_mm, i.height_mm])).collect();
        // A square picture in a 40 × 20 box: 20 × 20, centred; the rows' pictures stretched; the
        // third row's value isn't a picture: its page has the logo only.
        let (logo_at, row_at) = ([15.0, 5.0, 20.0, 20.0], [5.0, 25.0, 40.0, 20.0]);
        assert_eq!(geometry, [(0, logo_at), (0, row_at), (1, logo_at), (1, row_at), (2, logo_at)]);
        let data_of = |i: &Item| match &i.shape {
            Some(Shape::Image { data, width_px, height_px, .. }) => (data.clone(), (*width_px, *height_px)),
            _ => panic!("not an image"),
        };
        let (first, _) = data_of(images[0].1);
        let (again, _) = data_of(images[2].1);
        assert!(Arc::ptr_eq(&first.0, &again.0), "the logo's bytes are shared, not copied per page");
        assert_eq!(data_of(images[1].1).1, (4, 1));
        assert_eq!(data_of(images[3].1).1, (1, 2));
        let html = html::to_html(&doc);
        assert_eq!(html.matches("<image ").count(), 5);
        assert!(html.contains("preserveAspectRatio=\"none\" href=\"data:image/png;base64,iVBOR"));
    }

    #[test]
    fn pictures_keep_their_proportions_in_any_box() {
        assert_eq!(fitted(ImageFit::Contain, None, 40.0, 20.0, 400, 100), (0.0, 5.0, 40.0, 10.0));
        assert_eq!(fitted(ImageFit::Contain, None, 40.0, 20.0, 100, 400), (17.5, 0.0, 5.0, 20.0));
        assert_eq!(fitted(ImageFit::Stretch, None, 40.0, 20.0, 100, 400), (0.0, 0.0, 40.0, 20.0));
        assert_eq!(fitted(ImageFit::Contain, None, 0.0, 20.0, 1, 1), (0.0, 0.0, 0.0, 20.0));
        assert_eq!(fitted(ImageFit::Contain, None, 10.0, 10.0, 0, 5), (0.0, 0.0, 10.0, 10.0));
    }

    #[test]
    fn pictures_go_where_their_anchor_says_and_can_cover_their_box() {
        let (start, end) = (Some(ImageAnchor::Start), Some(ImageAnchor::End));
        // Kept in proportion: the room left goes after, before or around the picture.
        assert_eq!(fitted(ImageFit::Contain, start, 40.0, 20.0, 100, 400), (0.0, 0.0, 5.0, 20.0));
        assert_eq!(fitted(ImageFit::Contain, end, 40.0, 20.0, 100, 400), (35.0, 0.0, 5.0, 20.0));
        assert_eq!(fitted(ImageFit::Contain, end, 40.0, 20.0, 400, 100), (0.0, 10.0, 40.0, 10.0));
        // Covering a 40 × 20 box, a square picture is 40 × 40: 20 mm overflow, top and bottom.
        assert_eq!(fitted(ImageFit::Cover, None, 40.0, 20.0, 10, 10), (0.0, -10.0, 40.0, 40.0));
        assert_eq!(fitted(ImageFit::Cover, start, 40.0, 20.0, 10, 10), (0.0, 0.0, 40.0, 40.0));
        assert_eq!(fitted(ImageFit::Cover, end, 20.0, 20.0, 40, 10), (-60.0, 0.0, 80.0, 20.0));
        // In pixels: the half of the square the box shows, the quarter of the wide picture.
        assert_eq!(cover_crop(None, 40.0, 20.0, 10, 10), (0, 3, 10, 5));
        assert_eq!(cover_crop(start, 40.0, 20.0, 10, 10), (0, 0, 10, 5));
        assert_eq!(cover_crop(end, 20.0, 20.0, 40, 10), (30, 0, 10, 10));
        assert_eq!(cover_crop(None, 20.0, 10.0, 2, 1), (0, 0, 2, 1), "already the box's shape");
        assert_eq!(cover_crop(None, 0.0, 10.0, 8, 8), (0, 0, 8, 8), "no box: the whole picture");
        assert_eq!(fitted(ImageFit::Cover, None, 0.0, 10.0, 8, 8), (0.0, 0.0, 0.0, 10.0));
    }

    #[test]
    fn a_covering_picture_is_cut_to_the_part_its_anchor_keeps() {
        // 40 × 10 pixels: red, green then blue columns (10, 20 and 10 wide).
        let mut px = Vec::new();
        for _ in 0..10 {
            for x in 0..40 {
                px.extend(match x {
                    0..10 => [255, 0, 0, 255],
                    10..30 => [0, 255, 0, 255],
                    _ => [0, 0, 255, 255],
                });
            }
        }
        let stripes = reportcraft_core::image::ImageData(pixels::encode_png(&pixels::Rgba { width: 40, height: 10, pixels: px }).unwrap().into());
        let shown = |anchor| {
            let mut r = Report::new("t");
            r.page.height_mm = 60.0;
            r.page.margin_mm = 5.0;
            let square = Element {
                x_mm: 3.0,
                width_mm: 20.0,
                height_mm: 20.0,
                ..el(Content::Image { data: Some(stripes.clone()), field: None, fit: ImageFit::Cover, anchor })
            };
            r.detail = Band { height_mm: 20.0, elements: vec![square], ..Band::default() };
            let doc = layout(&r, &rows(), &Params::new()).unwrap();
            let items: Vec<&Item> = doc.pages.iter().flat_map(|p| &p.items).filter(|i| matches!(i.shape, Some(Shape::Image { .. }))).collect();
            assert_eq!(items.len(), rows().rows.len());
            let Some(Shape::Image { format, width_px, height_px, data }) = &items[0].shape else { panic!("not an image") };
            assert_eq!([items[0].x_mm, items[0].y_mm, items[0].width_mm, items[0].height_mm], [8.0, 5.0, 20.0, 20.0], "the box, not the picture");
            let Some(Shape::Image { data: other, .. }) = &items[1].shape else { panic!("not an image") };
            assert!(Arc::ptr_eq(&data.0, &other.0), "cut once, shared by every row");
            let picture = Picture { format: *format, width_px: *width_px, height_px: *height_px, data: data.clone() };
            let cut = pixels::decode(&picture).unwrap();
            assert_eq!((cut.width, cut.height), (10, 10));
            let colours: std::collections::BTreeSet<&[u8]> = cut.pixels.chunks(4).collect();
            colours.into_iter().map(<[u8]>::to_vec).collect::<Vec<_>>()
        };
        assert_eq!(shown(Some(ImageAnchor::Start)), [vec![255, 0, 0, 255]]);
        assert_eq!(shown(None), [vec![0, 255, 0, 255]]);
        assert_eq!(shown(Some(ImageAnchor::End)), [vec![0, 0, 255, 255]]);
    }
}
