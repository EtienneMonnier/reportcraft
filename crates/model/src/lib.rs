//! ReportCraft model (L1): the report definition, a versioned and serde-stable document.
//!
//! A report is banded: a report header, a page header, one header and footer per group, the
//! detail band (once per row), a page footer and a report footer. Positions are in millimetres
//! from the band's top-left corner.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod format;
mod params;
mod view;

pub use format::{DateNumber, Format, LOCALES, LocaleStyle, MAX_DECIMALS, MAX_FORMAT_TEXT, TextCase, locale_or_default, locale_style};
pub use params::{MAX_VALUES, ParamType, ParamValue, Parameter, resolve as resolve_parameters};
pub use view::{Bookmark, Filter, MAX_BOOKMARK_NAME, MAX_BOOKMARKS, MAX_FILTER_VALUES, MAX_FILTERS, Range, bookmark_name_is_valid};

pub use reportcraft_barcode::{EcLevel, Symbology};
pub use reportcraft_core::image::ImageData;
use reportcraft_core::{Column, Error, FieldType, Result, limits};
use serde::{Deserialize, Serialize};

/// The report file format version this build writes. Every persisted file carries one.
pub const FORMAT_VERSION: u32 = 1;

/// A report definition (`*.rcr.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub format_version: u32,
    pub title: String,
    /// How numbers and dates are written (`en`, `en-US`, `fr`, `de-CH`…; unknown tags write as `en`).
    #[serde(default = "default_locale")]
    pub locale: String,
    #[serde(default)]
    pub page: PageSetup,
    #[serde(default)]
    pub parameters: Vec<Parameter>,
    /// Computed fields: each row gets a value per formula, usable wherever a field is (elements,
    /// groups, sort, totals, other formulas, subreport links).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formulas: Vec<FormulaField>,
    /// Rows are sorted by these fields before grouping (after the group fields).
    #[serde(default)]
    pub sort: Vec<SortKey>,
    /// Outermost group first.
    #[serde(default)]
    pub groups: Vec<Group>,
    #[serde(default)]
    pub report_header: Band,
    #[serde(default)]
    pub page_header: Band,
    #[serde(default)]
    pub detail: Band,
    #[serde(default)]
    pub page_footer: Band,
    #[serde(default)]
    pub report_footer: Band,
    /// Where the rows come from: a saved connection, by name, and its queries. Absent, the data is
    /// given when the report runs (a CSV file, a query on the command line…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<DataBinding>,
    /// Viewers' filters saved under a name ("North, last quarter"): applying one replaces the
    /// viewer's filters with its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarks: Vec<Bookmark>,
}

/// A report's data: the name of a saved connection (its address and password stay on each
/// computer, never in the report) and the queries run on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataBinding {
    /// A saved connection's name (`odoo-prod`): each computer saves its own under that name.
    pub connection: String,
    /// The report's query, in the database's own SQL; parameters as `:name`.
    pub query: String,
    /// Queries for the datasets subreports read, on the same connection.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub datasets: Vec<DatasetQuery>,
}

/// The query of one named dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetQuery {
    pub name: String,
    pub query: String,
}

/// Most dataset queries one report may hold.
pub const MAX_DATASET_QUERIES: usize = 32;
/// Longest query a report may hold, in bytes.
pub const MAX_QUERY_BYTES: usize = 1024 * 1024;

impl DataBinding {
    /// Problems that make the binding unusable: a bad connection name, an empty or huge query, a
    /// dataset named twice.
    pub fn validate(&self) -> Result<()> {
        let c = &self.connection;
        if c.is_empty() || c.len() > 64 || !c.chars().all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '.') {
            return Err(Error::Invalid(format!("data: connection name `{c}` must be 1 to 64 letters, digits, `_`, `-` or `.`")));
        }
        let query = |q: &str, what: &str| {
            if q.trim().is_empty() {
                Err(Error::Invalid(format!("data: {what} is empty")))
            } else if q.len() > MAX_QUERY_BYTES {
                Err(Error::TooLarge(format!("data: {what} is longer than 1 MiB")))
            } else {
                Ok(())
            }
        };
        query(&self.query, "the query")?;
        if self.datasets.len() > MAX_DATASET_QUERIES {
            return Err(Error::TooLarge(format!("data: more than {MAX_DATASET_QUERIES} dataset queries")));
        }
        for (i, d) in self.datasets.iter().enumerate() {
            if d.name.trim().is_empty() || !d.name.chars().all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '-') {
                return Err(Error::Invalid(format!("data: dataset `{}` must be letters, digits, `_` or `-`", d.name)));
            }
            if self.datasets.iter().take(i).any(|o| o.name == d.name) {
                return Err(Error::Invalid(format!("data: dataset `{}` has two queries", d.name)));
            }
            query(&d.query, &format!("the query of dataset `{}`", d.name))?;
        }
        Ok(())
    }
}

/// Whether a `strftime`-style pattern only uses known directives.
pub fn date_pattern_is_valid(pattern: &str) -> bool {
    pattern.len() <= 200 && !chrono::format::StrftimeItems::new(pattern).any(|i| matches!(i, chrono::format::Item::Error))
}

/// A named formula, computed for every row (`"margin": "[price] - [cost]"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormulaField {
    pub name: String,
    /// Excel-style: `IF([qty] > 10, [price] * 0.9, [price])` (see `reportcraft_expr`).
    pub expression: String,
}

/// Most named formulas one report may declare.
pub const MAX_FORMULAS: usize = 256;

/// Whether a formula name is letters, digits and `_`, not starting with a digit.
fn formula_name_is_valid(name: &str) -> bool {
    name.len() <= 64 && name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn default_locale() -> String {
    "en".to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PageSetup {
    /// A standard size; when set, it decides the page size and `width_mm`/`height_mm` are ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<Paper>,
    #[serde(default, skip_serializing_if = "Orientation::is_portrait")]
    pub orientation: Orientation,
    #[serde(default = "a4_width")]
    pub width_mm: f64,
    #[serde(default = "a4_height")]
    pub height_mm: f64,
    pub margin_mm: f64,
    /// Group and detail bands flow down one column, then the next; report and page headers and
    /// footers span the page.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub columns: u8,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub column_gap_mm: f64,
    /// `down`: fill a column, then the next (lists). `across`: fill a row of columns with detail
    /// bands, then the next row (labels); group headers and footers start a new row.
    #[serde(default, skip_serializing_if = "ColumnOrder::is_down")]
    pub column_order: ColumnOrder,
    /// One page fitted to its content (a dashboard): as wide as its bands' elements with the
    /// margins around them, as tall as the bands laid out; the paper's size and the page breaks
    /// are ignored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fit_to_content: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnOrder {
    #[default]
    Down,
    Across,
}

impl ColumnOrder {
    fn is_down(&self) -> bool {
        *self == ColumnOrder::Down
    }
}

/// Most columns a page may have.
/// The largest page side (mm): 5 m, a little under PDF's own limit of 200 inches.
pub const MAX_PAGE_MM: f64 = 5_000.0;

pub const MAX_COLUMNS: u8 = 16;

fn a4_width() -> f64 {
    210.0
}
fn a4_height() -> f64 {
    297.0
}
fn one() -> u8 {
    1
}
fn is_one(n: &u8) -> bool {
    *n == 1
}
fn is_zero(n: &f64) -> bool {
    *n == 0.0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paper {
    A3,
    A4,
    A5,
    Letter,
    Legal,
}

impl Paper {
    /// Portrait width and height in millimetres.
    pub fn size_mm(self) -> (f64, f64) {
        match self {
            Paper::A3 => (297.0, 420.0),
            Paper::A4 => (210.0, 297.0),
            Paper::A5 => (148.0, 210.0),
            Paper::Letter => (215.9, 279.4),
            Paper::Legal => (215.9, 355.6),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    #[default]
    Portrait,
    Landscape,
}

impl Orientation {
    fn is_portrait(&self) -> bool {
        *self == Orientation::Portrait
    }
}

impl PageSetup {
    /// A standard paper size, 15 mm margins, one column.
    pub fn paper(paper: Paper, orientation: Orientation) -> Self {
        Self { paper: Some(paper), orientation, ..Self::default() }
    }

    /// The page's width and height: the paper's when set, else `width_mm`/`height_mm`; landscape
    /// puts the long side across.
    pub fn size(&self) -> (f64, f64) {
        let (w, h) = self.paper.map_or((self.width_mm, self.height_mm), Paper::size_mm);
        if self.orientation == Orientation::Landscape && w < h { (h, w) } else { (w, h) }
    }

    /// Width between the margins.
    pub fn body_width(&self) -> f64 {
        self.size().0 - 2.0 * self.margin_mm
    }

    /// Width of one column (the body width when there is one column).
    pub fn column_width(&self) -> f64 {
        let n = f64::from(self.columns.max(1));
        (self.body_width() - self.column_gap_mm * (n - 1.0)) / n
    }
}

impl Default for PageSetup {
    /// A4 portrait, 15 mm margins.
    fn default() -> Self {
        Self {
            paper: None,
            orientation: Orientation::Portrait,
            width_mm: a4_width(),
            height_mm: a4_height(),
            margin_mm: 15.0,
            columns: 1,
            column_gap_mm: 0.0,
            column_order: ColumnOrder::Down,
            fit_to_content: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SortKey {
    pub field: String,
    #[serde(default)]
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub field: String,
    /// Starts the group on a new page when it fits on one page but not in the room left.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_together: bool,
    /// Prints the group's header again at the top of each page the group continues on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repeat_header: bool,
    /// Starts every group on a new page (except one that already starts a page).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub page_break_before: bool,
    /// Numbers pages within each group: the page a group starts on is its page 1, and the total
    /// is the group's ("page 1 / 2" of each invoice). A page two groups share belongs to the one
    /// that starts on it; with `page_break_before` none is shared.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub restart_page_numbers: bool,
    /// Widow and orphan control: at least this many of the group's detail rows together on a
    /// page where the group starts (with its header) and where it ends; a group with fewer rows
    /// keeps them all together. Heights are the bands' own, so rows that grow can still split.
    /// A request no page could hold is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_rows: Option<u32>,
    #[serde(default)]
    pub header: Band,
    #[serde(default)]
    pub footer: Band,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Band {
    #[serde(default)]
    pub height_mm: f64,
    #[serde(default)]
    pub elements: Vec<Element>,
    /// A formula: the band is printed only when it is TRUE (or a non-zero number), and takes no
    /// room otherwise. FALSE, 0 and a blank hide it; an error never hides it. Read with the
    /// band's current row and rows, as formula elements are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_if: Option<String>,
    /// A formula: when TRUE (or a non-zero number), the band starts a new page (unless the page
    /// has nothing on it yet). An error or a blank never breaks the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_break_before_if: Option<String>,
    /// A formula: when TRUE (or a non-zero number) for the band's row, what follows it starts on
    /// a new page (a report header on a page of its own, a page per order). When nothing
    /// follows, no page is added; an error or a blank never breaks the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_break_after_if: Option<String>,
    /// On the detail band: at most this many rows (labels, in labels across) on a page; the next
    /// one starts a new page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows_per_page: Option<u32>,
    /// Never print this band alone at the bottom of a page or column: when what follows it
    /// doesn't fit after it, it moves on too. Honoured on group headers (what follows is the
    /// inner groups' headers and the first detail row), on the detail band (a group's last row
    /// and the footers that close after it, and the report footer after the last row), and on a
    /// subreport's report header (its first band: column titles never end a page alone).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_with_next: bool,
    /// Elements that aren't drawn (hidden by `visible_if`, or text with nothing to show) give
    /// their room back: the strips of the band only they cover close up, and the band gets
    /// shorter. A strip that also holds a shown element keeps its room.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_shrink: bool,
    /// Page headers and footers: not printed on the report's first page (a title page). A page
    /// header left out takes no room there; a page footer keeps its room.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_on_first_page: bool,
    /// Not printed, and taking no room, when every element showing data (fields, formulas,
    /// totals, parameters, barcodes and pictures read from a field; charts, cross-tabs and
    /// subreports with no rows) comes out blank or hidden; fixed text, lines and boxes don't
    /// count. A band without such elements always shows.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_when_blank: bool,
    /// On the detail band, with `rows_per_page`: after the last row of each outermost group (of
    /// the report, without groups), blank rows fill the page up to `rows_per_page`, drawing the
    /// band's lines and boxes only (the ruled lines of a form printed on plain paper, or the
    /// lines of a pre-printed one kept in step).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fill_rows: bool,
}

impl Band {
    pub fn is_empty(&self) -> bool {
        self.height_mm <= 0.0 && self.elements.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Element {
    pub x_mm: f64,
    pub y_mm: f64,
    pub width_mm: f64,
    pub height_mm: f64,
    #[serde(default)]
    pub style: TextStyle,
    pub content: Content,
    /// How the value is written; `None` writes it plainly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
    /// A formula: the element is drawn only when it is TRUE (or a non-zero number); FALSE, 0 and
    /// a blank hide it, an error never does. Its room in the band stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible_if: Option<String>,
    /// A formula giving the text's colour for this row (`IF([amount] < 0, "#c00", "")`): a
    /// `#rgb` or `#rrggbb` result replaces the style's colour; anything else keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_formula: Option<String>,
    /// The same for the background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_formula: Option<String>,
    /// A formula deciding whether the text is bold for this row (`[amount] > 1000`): TRUE (or a
    /// non-zero number) makes it bold, FALSE, 0 or a blank not; anything else keeps the style's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bold_if: Option<String>,
    /// Text that doesn't fit the box's width goes on to more lines (at its line breaks, then
    /// between words), and the box grows down to hold them: what lies below it in the band moves
    /// down as much, and the band grows. A cross-tab shows every line (up to 10,000), past its
    /// box's height, going on to the next pages under its headings again; what lies below it in
    /// the band follows its end. In a page header or footer, or beside a subreport, it fits its
    /// box.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_grow: bool,
    /// The box the element lies in, in a row of boxes laid side by side (an imported grid row):
    /// when every element of a box is hidden, the boxes after it in its row move left and those
    /// that grow share the width it leaves. Subreports keep their place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<Flow>,
}

/// A box of a row of boxes laid side by side in a band ([`Element::flow`]). The row spans its
/// boxes, from the leftmost one's left edge to the rightmost one's right edge; the room between a
/// box and the one before it goes with it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    /// The row: the boxes of a band with the same number share its width.
    pub row: u32,
    /// The box's left edge and width as designed, in millimetres from the band's left edge. The
    /// elements of a box are those with the same row, edge and width.
    pub x_mm: f64,
    pub width_mm: f64,
    /// The box takes a share of the width hidden boxes leave, in proportion to its width (a
    /// Bootstrap `col`); otherwise it keeps its width (`col-6`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grows: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    #[serde(default = "default_size")]
    pub size_pt: f64,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub align: Align,
    /// The text's colour (black when unset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Filled behind the element's box (none when unset).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Color>,
}

/// A colour, written `#rgb` or `#rrggbb` in report files and always `#rrggbb` when saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Color(pub u8, pub u8, pub u8);

impl Color {
    /// `#rgb` or `#rrggbb`; `None` for anything else.
    pub fn parse(text: &str) -> Option<Color> {
        if !color_is_valid(text) {
            return None;
        }
        let hex = text.strip_prefix('#')?;
        let digit = |i: usize| hex.get(i..=i).and_then(|d| u8::from_str_radix(d, 16).ok());
        if hex.len() == 3 {
            Some(Color(digit(0)? * 17, digit(1)? * 17, digit(2)? * 17))
        } else {
            let byte = |i: usize| hex.get(i..i + 2).and_then(|d| u8::from_str_radix(d, 16).ok());
            Some(Color(byte(0)?, byte(2)?, byte(4)?))
        }
    }

    /// `rrggbb`, without the `#` (DOCX, XLSX).
    pub fn hex(self) -> String {
        format!("{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

impl std::fmt::Display for Color {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "#{}", self.hex())
    }
}

impl TryFrom<String> for Color {
    type Error = String;
    fn try_from(text: String) -> std::result::Result<Self, Self::Error> {
        Color::parse(&text).ok_or_else(|| format!("colour `{text}` must be #rgb or #rrggbb"))
    }
}

impl From<Color> for String {
    fn from(c: Color) -> String {
        c.to_string()
    }
}

fn default_size() -> f64 {
    10.0
}

impl Default for TextStyle {
    fn default() -> Self {
        Self { size_pt: default_size(), bold: false, align: Align::Left, color: None, background: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// What an element shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Content {
    /// Fixed text.
    Text { text: String },
    /// The current row's value of a field (the last row of the group in a group footer).
    Field { field: String },
    /// An aggregate over the rows of the enclosing group, or of the whole report outside groups.
    Aggregate { function: AggregateFn, field: String },
    /// A parameter's value.
    Parameter { name: String },
    /// An Excel-style formula over the current row, parameters and the rows the band summarises:
    /// a field given directly to `SUM`, `COUNT`, `AVERAGE`, `MIN`, `MAX`, `COUNTA`, `SUMIF`,
    /// `COUNTIF` or `AVERAGEIF` covers the group's rows in a group header or footer and in the
    /// detail band (the innermost group, or the whole report), and every row in the report
    /// header and footer.
    Formula { expression: String },
    /// "Page N of M".
    PageNumber,
    /// When the report's data was read (from the database, or from the cache), with a date
    /// format or the locale's date and time.
    RefreshedAt,
    /// When the report was rendered.
    PrintedAt,
    /// A straight line from the element's top-left corner to its bottom-right corner: give it
    /// no height for a horizontal rule, no width for a vertical one.
    Line {
        #[serde(default = "thin")]
        thickness_mm: f64,
        #[serde(default = "black")]
        color: String,
    },
    /// A rectangle over the element's box: a border, a fill, or both.
    Rect {
        #[serde(default = "thin")]
        border_mm: f64,
        #[serde(default = "black")]
        border_color: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fill: Option<String>,
    },
    /// A barcode or QR code over the element's box, encoding a field of the current row or a
    /// fixed text. A value the symbology can't hold is written as text instead.
    Barcode {
        symbology: Symbology,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// The value printed under a linear barcode.
        #[serde(default = "yes")]
        show_text: bool,
        /// QR codes only.
        #[serde(default)]
        ec_level: EcLevel,
        /// Code 39 only: a modulo 43 check character after the value (Odoo's Code 39 has one).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        check: bool,
    },
    /// A PNG, JPEG, WebP or GIF picture over the element's box: embedded in the report (`data`, base64 in
    /// the file) or read from a field of the current row (base64 text, a `data:` URI, or a
    /// database blob holding a picture). A blank or unreadable value shows nothing.
    Image {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<ImageData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<String>,
        #[serde(default)]
        fit: ImageFit,
        /// Where the picture sits on the side it leaves free (kept proportions), or which part
        /// of it is kept (cover); centred when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<ImageAnchor>,
    },
    /// A chart of the rows the band summarises (the group in a group band, every row in the
    /// report header and footer): `value` totalled by `function` for each `category`, in the order
    /// categories first appear. With `series`, each category's total is split by that field's
    /// values (in the order they first appear): a bar per series side by side, or stacked, a line
    /// per series, and a legend of the series above the plot. With `more_values`, the series are
    /// `value` and those fields instead (sales and costs side by side), each totalled by
    /// `function`. Pies ignore `series` and `more_values`.
    Chart {
        /// Bars, a line or a pie.
        chart: ChartKind,
        category: String,
        value: String,
        /// Bars and lines: more fields totalled beside `value`, each a series named by its field
        /// (`series` is then ignored).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        more_values: Vec<String>,
        #[serde(default = "sum")]
        function: AggregateFn,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        /// Bars and lines: a value scale on the left, in round steps (1, 2, 2.5 or 5 times a
        /// power of ten), each written in the chart's format with a light gridline across.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        axis: bool,
        /// Bars and lines: no total written over each bar or point (the scale tells them).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        hide_values: bool,
        /// Bars and lines: the field whose values split each category's total into series.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        series: Option<String>,
        /// Bars with series: one bar per category, the series stacked in it (those below zero
        /// stacked downwards), each total written inside its part when it fits and the stack's
        /// total over it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stacked: bool,
        /// Stacked bars as shares: each part as a percentage of its category's total, every
        /// bar as tall as 100 %.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        percent: bool,
        /// Where the legend goes (of the series, or of a pie's categories with their shares):
        /// above the plot, right of a pie when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        legend: Option<LegendPosition>,
        /// Bars and lines: another value drawn as a line over them, on its own scale on the
        /// right (with the value scale), named in the legend beside the series.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line: Option<Box<ChartValue>>,
        /// Scatter: the value totalled across (`value` is totalled up); with the value scale,
        /// both scales and their fields' names.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        x: Option<Box<ChartValue>>,
    },
    /// A KPI tile, as dashboards show them: `value` totalled by `function` over the rows the band
    /// summarises, in large type under its caption (`label`, else the total's name). With a
    /// `target`, the share of it reached shows below, and the total is green when it reaches the
    /// target and red when it doesn't (the other way round with `lower_is_better`: costs, delays).
    Kpi {
        value: String,
        #[serde(default = "sum")]
        function: AggregateFn,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<Target>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        lower_is_better: bool,
        /// Totals per period of a date field: the tile then shows the last period's total (its
        /// name beside the caption), the change from the period before and a sparkline of them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trend: Option<Trend>,
    },
    /// A slicer, as dashboards have them: the values of `field` over all the data, one per line in
    /// ascending order under its caption (`label`, else the field's name), each with a box ticked
    /// when the viewer's filters keep it. A click on a value in the designer's preview filters the
    /// report on it, as a click on a chart's bar does. Values that don't fit the element's height
    /// are left out, with a last line saying how many. Shown as a drop-down, it is one box with
    /// the values kept; as a range, the two values the filter keeps the rows between (numbers, or
    /// dates by the day) over a track of all of them; a click on either opens its choices.
    Slicer {
        field: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(default, skip_serializing_if = "SlicerDisplay::is_list")]
        display: SlicerDisplay,
    },
    /// A cross-tab of the rows the band summarises: one line per value of `rows`, one column per
    /// value of `columns` (both in ascending order), each cell `value` totalled by `function`,
    /// with totals on the right and at the bottom. It fits the element's height, the lines that
    /// don't fit summed up in a last line saying how many, or shows them all across pages
    /// (`can_grow`).
    Crosstab {
        rows: String,
        columns: String,
        value: String,
        #[serde(default = "sum")]
        function: AggregateFn,
        #[serde(default = "yes")]
        totals: bool,
        /// More totals in each cell, one under the other below `value`'s, each line naming them
        /// ("amount", "days (average)"): totalled by their own function (the cross-tab's when
        /// absent) and written in their own format (when absent, as `value`: in the element's
        /// format, counts as whole numbers). At most `MAX_CROSSTAB_VALUES` values in all.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        more_values: Vec<ChartValue>,
    },
    /// Another report laid out in this element's place, over a dataset of its own, flowing
    /// across pages below the band's other elements. With `links`, it reads only the rows that
    /// match the current row (an invoice's lines, a customer's rentals).
    Subreport {
        report: Box<Report>,
        /// The named dataset it reads (loaded with `"dataset": name`).
        dataset: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        links: Vec<SubreportLink>,
        /// With no matching rows, show nothing (else its headers and footers, totals at zero).
        #[serde(default = "yes")]
        hide_when_empty: bool,
        /// Its report header (column titles) printed again at the top of each page or column
        /// the subreport continues on.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        repeat_header: bool,
        /// Totals it hands the parent: each a field of the parent's rows, usable in its formulas,
        /// totals, groups and conditions like the data's own.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        results: Vec<SubreportResult>,
    },
}

/// How a picture fills its element's box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFit {
    /// As large as the box allows with its proportions kept, centred.
    #[default]
    Contain,
    /// Stretched to the box.
    Stretch,
    /// Fills the box with its proportions kept: what overflows is cut off (a photo in a square).
    Cover,
}

/// Where a picture goes along the side of its box where it doesn't fit exactly: the left or top
/// (`start`), the middle, or the right or bottom (`end`). Only one side ever has room to spare
/// (kept proportions) or overflows (cover), so one setting covers both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageAnchor {
    Start,
    #[default]
    Center,
    End,
}

/// How a chart draws its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChartKind {
    Bar,
    Line,
    Pie,
    /// A point per category (and series): its `x` total across, its value's up.
    Scatter,
}

/// Where a chart's legend goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LegendPosition {
    /// Above the plot, its entries side by side (series' default).
    Top,
    /// Below the categories' names, side by side.
    Bottom,
    /// In a column left of the plot or pie.
    Left,
    /// In a column right of the plot or pie (a pie's default).
    Right,
    /// No legend.
    #[serde(rename = "none")]
    Hidden,
}

/// A KPI tile's target: a number (`1000`), or a formula (`"SUM([budget])"`, `"PARAM(\"goal\")"`,
/// `"[last_year] * 1.1"`) worked out over the rows the tile totals, as a formula element in its
/// band would be. A formula whose result isn't a number gives the tile no target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    Value(f64),
    Formula(String),
}

/// A KPI tile's trend: its total per period of the `date` field (ISO dates or date-times).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trend {
    pub date: String,
    #[serde(default)]
    pub period: Period,
}

/// How a slicer shows its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlicerDisplay {
    /// One line per value, each with a tick box.
    #[default]
    List,
    /// One box with the values kept ("All" without a filter), the others offered on a click.
    Dropdown,
    /// The lowest and highest value kept, over a track of the field's values (numbers, or dates
    /// by the day): the filter keeps the rows between them.
    Range,
}

impl SlicerDisplay {
    fn is_list(&self) -> bool {
        *self == SlicerDisplay::List
    }
}

/// A stretch of the calendar a trend totals: weeks start on Monday (ISO weeks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Day,
    Week,
    #[default]
    Month,
    Quarter,
    Year,
}

/// A value an element totals beside its own, with its own function and format: a chart's line
/// drawn over bars on a scale of its own (the days rented over the sales), a scatter's value
/// across, a cross-tab's other totals in each cell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartValue {
    /// The field totalled for each category (each cell).
    pub value: String,
    /// How it is totalled: the element's own function when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub function: Option<AggregateFn>,
    /// How its totals and a chart's scale are written. When absent, a chart writes plain
    /// numbers (a scale of its own is for another unit than the chart's); a cross-tab writes
    /// them as its first value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
}

fn sum() -> AggregateFn {
    AggregateFn::Sum
}

/// Most columns a cross-tab draws (the rest are left out).
pub const MAX_CROSSTAB_COLUMNS: usize = 40;

/// Most values a cross-tab shows in each cell, its first included (the rest are left out).
pub const MAX_CROSSTAB_VALUES: usize = 8;

/// Most categories a chart draws (the rest are left out, with a diagnostic).
pub const MAX_CHART_CATEGORIES: usize = 60;

/// Most series a chart draws (the rest are left out).
pub const MAX_CHART_SERIES: usize = 24;

/// Longest caption of a KPI tile.
pub const MAX_KPI_LABEL: usize = 200;

/// A total a subreport hands its parent: `function` of its `field` (a column of its dataset or
/// one of its named formulas) over the rows it shows for each parent row, as the parent's field
/// `name`. A sum or count over no rows is 0; an average, minimum or maximum is empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubreportResult {
    pub name: String,
    pub function: AggregateFn,
    pub field: String,
}

/// Most results one subreport may hand its parent.
pub const MAX_SUBREPORT_RESULTS: usize = 32;

/// A subreport reads the rows whose `child` field equals the current row's `parent` field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubreportLink {
    pub parent: String,
    pub child: String,
}

/// Reports nest at most this deep, the main report included.
pub const MAX_SUBREPORT_DEPTH: usize = 3;

/// Most rows a detail band's `rows_per_page` may ask for.
pub const MAX_ROWS_PER_PAGE: u32 = 100_000;

fn yes() -> bool {
    true
}

fn thin() -> f64 {
    0.3
}

fn black() -> String {
    "#000000".to_owned()
}

/// Thickest line or border accepted.
pub const MAX_LINE_MM: f64 = 50.0;

/// Whether a colour is `#rgb` or `#rrggbb` (the only forms accepted, so a colour can never carry
/// anything else into an output).
pub fn color_is_valid(color: &str) -> bool {
    let hex = color.strip_prefix('#').unwrap_or("");
    (hex.len() == 3 || hex.len() == 6) && hex.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AggregateFn {
    Sum,
    Count,
    Avg,
    Min,
    Max,
}

impl Report {
    /// An empty report on an A4 page.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            title: title.into(),
            locale: default_locale(),
            page: PageSetup::default(),
            parameters: Vec::new(),
            formulas: Vec::new(),
            sort: Vec::new(),
            groups: Vec::new(),
            report_header: Band::default(),
            page_header: Band::default(),
            detail: Band::default(),
            page_footer: Band::default(),
            report_footer: Band::default(),
            data: None,
            bookmarks: Vec::new(),
        }
    }

    /// Reads a report file, migrating older format versions and validating the result.
    pub fn from_json(text: &str) -> Result<Self> {
        let report: Report = serde_json::from_str(text).map_err(|e| Error::Invalid(format!("report file: {e}")))?;
        if report.format_version == 0 || report.format_version > FORMAT_VERSION {
            return Err(Error::Unsupported(format!("report format version {} (this build reads 1 to {FORMAT_VERSION})", report.format_version)));
        }
        report.validate()?;
        Ok(report)
    }

    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).map_err(|e| Error::Invalid(e.to_string()))
    }

    /// How far right the bands' elements reach from the left margin (mm); `None` without any.
    pub fn content_right_mm(&self) -> Option<f64> {
        self.bands().iter().flat_map(|(_, b)| &b.elements).map(|e| e.x_mm + e.width_mm).filter(|r| r.is_finite()).reduce(f64::max)
    }

    /// The width of a page fitted to its content: the margins around its elements, at most the
    /// largest page (5 m); the paper's width when it has none.
    pub fn fitted_width_mm(&self) -> f64 {
        let paper = self.page.size().0;
        self.content_right_mm().filter(|right| *right > 0.0).map_or(paper, |right| (right + 2.0 * self.page.margin_mm).min(MAX_PAGE_MM))
    }

    /// Every band in print order with its name, for checks and tools.
    pub fn bands(&self) -> Vec<(String, &Band)> {
        let mut out = vec![("report_header".to_owned(), &self.report_header), ("page_header".to_owned(), &self.page_header)];
        for (i, g) in self.groups.iter().enumerate() {
            out.push((format!("groups[{i}].header"), &g.header));
        }
        out.push(("detail".to_owned(), &self.detail));
        for (i, g) in self.groups.iter().enumerate().rev() {
            out.push((format!("groups[{i}].footer"), &g.footer));
        }
        out.push(("page_footer".to_owned(), &self.page_footer));
        out.push(("report_footer".to_owned(), &self.report_footer));
        out
    }

    /// The band called `name` as `bands` names it (`detail`, `groups[0].header`…), to edit.
    pub fn band_mut(&mut self, name: &str) -> Option<&mut Band> {
        match name {
            "report_header" => Some(&mut self.report_header),
            "page_header" => Some(&mut self.page_header),
            "detail" => Some(&mut self.detail),
            "page_footer" => Some(&mut self.page_footer),
            "report_footer" => Some(&mut self.report_footer),
            other => {
                let (index, part) = other.strip_prefix("groups[")?.split_once("].")?;
                let group = self.groups.get_mut(index.parse::<usize>().ok()?)?;
                match part {
                    "header" => Some(&mut group.header),
                    "footer" => Some(&mut group.footer),
                    _ => None,
                }
            }
        }
    }

    /// Rejects geometry and sizes a render could not honour.
    pub fn validate(&self) -> Result<()> {
        self.validate_at(0)
    }

    fn validate_at(&self, depth: usize) -> Result<()> {
        let p = &self.page;
        let finite_pos = |v: f64| v.is_finite() && v >= 0.0;
        let (width, height) = p.size();
        if !(finite_pos(width) && finite_pos(height) && finite_pos(p.margin_mm) && finite_pos(p.column_gap_mm)) {
            return Err(Error::Invalid("page sizes must be finite and not negative".into()));
        }
        if width > MAX_PAGE_MM || height > MAX_PAGE_MM {
            return Err(Error::TooLarge("page larger than 5 m".into()));
        }
        let body = height - 2.0 * p.margin_mm;
        if p.body_width() <= 0.0 || body <= 0.0 {
            return Err(Error::Invalid("margins leave no room on the page".into()));
        }
        if p.columns == 0 || p.columns > MAX_COLUMNS {
            return Err(Error::Invalid(format!("columns must be between 1 and {MAX_COLUMNS}")));
        }
        if p.fit_to_content && p.columns > 1 {
            return Err(Error::Invalid("a page fitted to its content has one column".into()));
        }
        if p.column_width() <= 0.0 {
            return Err(Error::Invalid("the column gap leaves no room for the columns".into()));
        }
        if let Some(problem) = self.parameters.iter().flat_map(Parameter::declaration_problems).next() {
            return Err(Error::Invalid(problem));
        }
        self.validate_formulas()?;
        self.validate_results()?;
        view::validate_bookmarks(&self.bookmarks)?;
        if let Some(data) = &self.data {
            data.validate()?;
        }
        if self.groups.len() > limits::MAX_GROUPS {
            return Err(Error::TooLarge(format!("more than {} groups", limits::MAX_GROUPS)));
        }
        if let Some(g) = self.groups.iter().find(|g| g.min_rows.is_some_and(|n| n == 0 || n > MAX_ROWS_PER_PAGE)) {
            return Err(Error::Invalid(format!("group `{}`: rows kept together must be between 1 and {MAX_ROWS_PER_PAGE}", g.field)));
        }
        let fixed = self.page_header.height_mm + self.page_footer.height_mm;
        for (name, band) in self.bands() {
            for (what, c) in [
                ("visible_if", &band.visible_if),
                ("page_break_before_if", &band.page_break_before_if),
                ("page_break_after_if", &band.page_break_after_if),
            ] {
                if let Some(c) = c {
                    reportcraft_expr::parse(c).map_err(|e| Error::Invalid(format!("{name}: {what} `{c}`: {e}")))?;
                }
            }
            if !finite_pos(band.height_mm) {
                return Err(Error::Invalid(format!("{name}: height must be finite and not negative")));
            }
            if band.rows_per_page.is_some_and(|n| n == 0 || n > MAX_ROWS_PER_PAGE) {
                return Err(Error::Invalid(format!("{name}: rows per page must be between 1 and {MAX_ROWS_PER_PAGE}")));
            }
            if band.elements.len() > limits::MAX_ELEMENTS_PER_BAND {
                return Err(Error::TooLarge(format!("{name}: more than {} elements", limits::MAX_ELEMENTS_PER_BAND)));
            }
            let repeating = name == "page_header" || name == "page_footer";
            if !repeating && band.height_mm + fixed > body {
                return Err(Error::Invalid(format!("{name}: band is taller than the room between page header and footer")));
            }
            if band.elements.iter().filter(|e| matches!(e.content, Content::Subreport { .. })).count() > 1 {
                return Err(Error::Invalid(format!("{name}: one subreport per band (put the next one in another band)")));
            }
            for el in &band.elements {
                if let Content::Subreport { report, dataset, .. } = &el.content {
                    if depth + 1 >= MAX_SUBREPORT_DEPTH {
                        return Err(Error::TooLarge(format!(
                            "{name}: reports nest at most {MAX_SUBREPORT_DEPTH} deep (the main report, a subreport, one inside it)"
                        )));
                    }
                    if repeating {
                        return Err(Error::Invalid(format!("{name}: page headers and footers can't hold a subreport")));
                    }
                    if self.page.columns > 1 && self.page.column_order == ColumnOrder::Across {
                        return Err(Error::Invalid(format!("{name}: labels (columns across) can't hold a subreport")));
                    }
                    if dataset.trim().is_empty() || !dataset.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
                        return Err(Error::Invalid(format!("{name}: subreport dataset `{dataset}` must be letters, digits, `_` or `-`")));
                    }
                    if report.bands().iter().any(|(_, b)| b.elements.iter().any(|e| matches!(e.content, Content::PageNumber))) {
                        return Err(Error::Invalid(format!("{name}: page numbers belong to the main report, not a subreport")));
                    }
                    report.validate_at(depth + 1).map_err(|e| Error::Invalid(format!("{name}: subreport: {e}")))?;
                }
                let shape_ok = match &el.content {
                    Content::Line { thickness_mm, color } => (0.0..=MAX_LINE_MM).contains(thickness_mm) && color_is_valid(color),
                    Content::Rect { border_mm, border_color, fill } => {
                        (0.0..=MAX_LINE_MM).contains(border_mm) && color_is_valid(border_color) && fill.as_deref().is_none_or(color_is_valid)
                    }
                    _ => true,
                };
                if !shape_ok {
                    return Err(Error::Invalid(format!("{name}: line width must be 0 to {MAX_LINE_MM} mm and colours #rgb or #rrggbb")));
                }
                if let Content::Barcode { symbology, field, text, ec_level, check, .. } = &el.content {
                    match (field, text) {
                        (Some(_), None) => {}
                        (None, Some(t)) => {
                            reportcraft_barcode::encode_with(*symbology, t, *ec_level, *check)
                                .map_err(|e| Error::Invalid(format!("{name}: barcode: {e}")))?;
                        }
                        _ => return Err(Error::Invalid(format!("{name}: a barcode encodes either a `field` or a fixed `text`"))),
                    }
                }
                if let Content::Image { data, field, .. } = &el.content {
                    match (data, field) {
                        (Some(d), None) => {
                            reportcraft_core::image::Picture::of(d).map_err(|e| Error::Invalid(format!("{name}: image: {e}")))?;
                        }
                        (None, Some(_)) => {}
                        _ => return Err(Error::Invalid(format!("{name}: an image is either embedded (`data`) or read from a `field`"))),
                    }
                }
                if let Content::Formula { expression } = &el.content {
                    reportcraft_expr::parse(expression).map_err(|e| Error::Invalid(format!("{name}: formula `{expression}`: {e}")))?;
                }
                for (what, c) in [
                    ("visible_if", &el.visible_if),
                    ("color_formula", &el.color_formula),
                    ("background_formula", &el.background_formula),
                    ("bold_if", &el.bold_if),
                ] {
                    if let Some(c) = c {
                        reportcraft_expr::parse(c).map_err(|e| Error::Invalid(format!("{name}: element {what} `{c}`: {e}")))?;
                    }
                }
                if el.format.as_ref().and_then(Format::decimals).is_some_and(|d| d > MAX_DECIMALS) {
                    return Err(Error::Invalid(format!("{name}: at most {MAX_DECIMALS} decimals")));
                }
                if el.format.as_ref().is_some_and(|f| !f.texts_are_valid()) {
                    return Err(Error::Invalid(format!("{name}: a format's texts are at most {MAX_FORMAT_TEXT} characters")));
                }
                if let Some(Format::Date { pattern: Some(p), .. }) = &el.format
                    && !date_pattern_is_valid(p)
                {
                    return Err(Error::Invalid(format!("{name}: date pattern `{p}` is not valid")));
                }
                if ![el.x_mm, el.y_mm, el.width_mm, el.height_mm].into_iter().all(finite_pos)
                    || !(el.style.size_pt.is_finite() && el.style.size_pt > 0.0 && el.style.size_pt <= 400.0)
                {
                    return Err(Error::Invalid(format!("{name}: element geometry or font size out of range")));
                }
                if el.flow.is_some_and(|f| !(finite_pos(f.x_mm) && f.width_mm.is_finite() && f.width_mm > 0.0)) {
                    return Err(Error::Invalid(format!("{name}: an element's box must have a width and finite edges")));
                }
                if let Content::Slicer { label: Some(label), .. } = &el.content
                    && label.chars().count() > MAX_KPI_LABEL
                {
                    return Err(Error::Invalid(format!("{name}: a slicer's caption is at most {MAX_KPI_LABEL} characters")));
                }
                if let Content::Kpi { target, label, .. } = &el.content {
                    match target {
                        Some(Target::Value(t)) if !t.is_finite() => {
                            return Err(Error::Invalid(format!("{name}: a KPI tile's target must be a number")));
                        }
                        Some(Target::Formula(f)) => {
                            reportcraft_expr::parse(f).map_err(|e| Error::Invalid(format!("{name}: KPI target `{f}`: {e}")))?;
                        }
                        _ => {}
                    }
                    if label.as_ref().is_some_and(|l| l.chars().count() > MAX_KPI_LABEL) {
                        return Err(Error::Invalid(format!("{name}: a KPI tile's caption is at most {MAX_KPI_LABEL} characters")));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Why a field's format won't apply to its column's values, if it won't.
fn format_misfit(format: &Format, column: &Column) -> Option<String> {
    let field = &column.name;
    if format.is_numeric() && matches!(column.field_type, FieldType::Text | FieldType::Bool) {
        return Some(format!("`{field}` is not numeric: the number format won't apply"));
    }
    if matches!(format, Format::Boolean { .. }) && column.field_type == FieldType::Number {
        return Some(format!("`{field}` is not true or false: the yes/no format won't apply"));
    }
    let numeric = matches!(column.field_type, FieldType::Number | FieldType::Integer);
    match format {
        Format::Date { from: None, .. } if numeric => {
            Some(format!("`{field}` is a number: say how it stores dates (`from`: unix, unix_ms or excel), or the date format won't apply"))
        }
        Format::Date { from: Some(_), .. } if column.field_type == FieldType::Text => {
            Some(format!("`{field}` holds text: `from` reads dates stored as numbers, text dates are read as they are"))
        }
        _ => None,
    }
}

impl Report {
    /// The fields subreports hand this report (`SubreportResult`), in band order.
    pub fn subreport_results(&self) -> Vec<&SubreportResult> {
        self.bands()
            .into_iter()
            .flat_map(|(_, b)| &b.elements)
            .flat_map(|el| match &el.content {
                Content::Subreport { results, .. } => results.as_slice(),
                _ => &[],
            })
            .collect()
    }

    /// Subreport results: valid names, unique among themselves and the named formulas, a field
    /// each; links by data fields only, as they are computed before the named formulas.
    fn validate_results(&self) -> Result<()> {
        let mut seen: Vec<&str> = self.formulas.iter().map(|f| f.name.as_str()).collect();
        for (name, band) in self.bands() {
            for el in &band.elements {
                let Content::Subreport { results, links, .. } = &el.content else { continue };
                if results.is_empty() {
                    continue;
                }
                if results.len() > MAX_SUBREPORT_RESULTS {
                    return Err(Error::TooLarge(format!("{name}: a subreport hands its parent at most {MAX_SUBREPORT_RESULTS} results")));
                }
                for r in results {
                    if !formula_name_is_valid(&r.name) {
                        return Err(Error::Invalid(format!(
                            "{name}: result name `{}` must be letters, digits or `_`, not starting with a digit",
                            r.name
                        )));
                    }
                    if seen.iter().any(|s| s.eq_ignore_ascii_case(&r.name)) {
                        return Err(Error::Invalid(format!("{name}: result `{}` has the name of a formula or another result", r.name)));
                    }
                    if r.field.trim().is_empty() {
                        return Err(Error::Invalid(format!("{name}: result `{}` needs the subreport field it totals", r.name)));
                    }
                    seen.push(&r.name);
                }
                if let Some(l) = links.iter().find(|l| {
                    self.formulas.iter().any(|f| f.name.eq_ignore_ascii_case(&l.parent)) || seen.iter().any(|s| s.eq_ignore_ascii_case(&l.parent))
                }) {
                    return Err(Error::Invalid(format!(
                        "{name}: a subreport that hands results to its parent is linked by data fields: `{}` is computed after its results",
                        l.parent
                    )));
                }
            }
        }
        Ok(())
    }

    /// Named formulas: valid, unique names, formulas that parse, computed per row, no cycle.
    fn validate_formulas(&self) -> Result<()> {
        if self.formulas.len() > MAX_FORMULAS {
            return Err(Error::TooLarge(format!("more than {MAX_FORMULAS} formulas")));
        }
        for (i, f) in self.formulas.iter().enumerate() {
            if !formula_name_is_valid(&f.name) {
                return Err(Error::Invalid(format!("formulas[{i}]: name `{}` must be letters, digits or `_`, not starting with a digit", f.name)));
            }
            if self.formulas.iter().take(i).any(|g| g.name.eq_ignore_ascii_case(&f.name)) {
                return Err(Error::Invalid(format!("formulas[{i}]: `{}` is declared twice", f.name)));
            }
            let expr = reportcraft_expr::parse(&f.expression).map_err(|e| Error::Invalid(format!("formulas[{i}] `{}`: {e}", f.name)))?;
            if expr.uses_running() {
                return Err(Error::Invalid(format!(
                    "formulas[{i}] `{}`: a named formula is computed before the layout, which running totals follow: put RUNNINGSUM and RUNNINGCOUNT in a formula element",
                    f.name
                )));
            }
        }
        self.formula_order().map(|_| ())
    }

    /// The named formulas in an order where each comes after the formulas it reads (and a
    /// formula that totals its group after the formulas the groups are on); an error names a
    /// formula that depends on itself.
    pub fn formula_order(&self) -> Result<Vec<usize>> {
        let n = self.formulas.len();
        let index = |name: &str| self.formulas.iter().position(|f| f.name.eq_ignore_ascii_case(name));
        let mut deps: Vec<Vec<usize>> = Vec::with_capacity(n);
        for f in &self.formulas {
            let fields = reportcraft_expr::parse(&f.expression)
                .map(|e| {
                    let groups = e.uses_ranges().then_some(&self.groups).into_iter().flatten().map(|g| g.field.as_str());
                    e.fields().into_iter().chain(groups).filter_map(index).collect()
                })
                .unwrap_or_default();
            deps.push(fields);
        }
        let mut order = Vec::with_capacity(n);
        let mut done = vec![false; n];
        while order.len() < n {
            let ready = (0..n).find(|&i| {
                !done.get(i).copied().unwrap_or(true) && deps.get(i).is_some_and(|d| d.iter().all(|&j| done.get(j).copied().unwrap_or(false)))
            });
            let Some(i) = ready else {
                let stuck: Vec<&str> =
                    (0..n).filter(|&i| !done.get(i).copied().unwrap_or(true)).filter_map(|i| self.formulas.get(i)).map(|f| f.name.as_str()).collect();
                return Err(Error::Invalid(format!("formulas depend on each other in a circle: {}", stuck.join(", "))));
            };
            if let Some(d) = done.get_mut(i) {
                *d = true;
            }
            order.push(i);
        }
        Ok(order)
    }
}

/// A chart's fields against the data's columns, and a chart where no rows are summarised.
/// What a total in a page header gets.
const PAGE_HEADER_TOTALS: &str = "a page header is drawn before its page is laid out and totals no rows: put page totals in the page footer (a running total over \"report\" works here)";

fn check_chart(at: &str, fields: &[&String], columns: Option<&[Column]>, no_rows: bool) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    if let Some(cols) = columns {
        for f in fields {
            if !cols.iter().any(|c| c.name.eq_ignore_ascii_case(f)) {
                let names: Vec<&str> = cols.iter().map(|c| c.name.as_str()).collect();
                out.push(Diagnostic::error(at, format!("unknown field `{f}` (the data has: {})", names.join(", "))));
            }
        }
    }
    if no_rows {
        out.push(Diagnostic::warning(at, "a page header totals no rows: this chart is empty (in the page footer, it charts the page's rows)"));
    }
    out
}

/// A chart's several values: what they leave out (a split field, a pie's or a scatter's other
/// values and line), and a scatter's value across, which it needs.
fn check_chart_values(
    at: &str,
    chart: ChartKind,
    series: Option<&str>,
    (more_values, line, x): (&[String], Option<&ChartValue>, Option<&ChartValue>),
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let name = match chart {
        ChartKind::Pie => "a pie",
        ChartKind::Scatter => "a scatter",
        ChartKind::Bar | ChartKind::Line => "",
    };
    if !name.is_empty() && line.is_some() {
        out.push(Diagnostic::warning(at, format!("{name} draws no line: its `line` is ignored")));
    }
    if chart == ChartKind::Scatter && x.is_none() {
        out.push(Diagnostic::warning(at, "a scatter needs a value across (`x`): it draws nothing without one"));
    }
    if more_values.is_empty() {
        return out;
    }
    if !name.is_empty() {
        out.push(Diagnostic::warning(at, format!("{name} shows its first value only: its other values are ignored")));
    } else if let Some(field) = series {
        out.push(Diagnostic::warning(at, format!("with several values, the series are the values: `{field}` splits nothing")));
    }
    if more_values.len() >= MAX_CHART_SERIES {
        out.push(Diagnostic::warning(at, format!("a chart shows at most {MAX_CHART_SERIES} series: the other values are left out")));
    }
    out
}

/// Bookmarks' filters on a field that neither the data, nor a named formula, nor a subreport's
/// result has: such a filter is ignored when the bookmark is applied.
fn check_bookmarks(bookmarks: &[Bookmark], columns: Option<&[Column]>) -> Vec<Diagnostic> {
    let Some(cols) = columns else { return Vec::new() };
    let known = |field: &str| cols.iter().any(|c| c.name.eq_ignore_ascii_case(field));
    let mut out = Vec::new();
    for (i, b) in bookmarks.iter().enumerate() {
        for f in b.filters.iter().filter(|f| !known(&f.field)) {
            out.push(Diagnostic::warning(
                format!("bookmarks[{i}]"),
                format!("bookmark `{}` filters on `{}`, which the data doesn't have: that filter is ignored", b.name, f.field),
            ));
        }
    }
    out
}

/// A cross-tab's fields, the data's (a page header has no rows to sum up), and its values: no
/// more than a cell shows.
fn check_crosstab(
    at: &str,
    (rows, across): (&String, &String),
    (value, more_values): (&String, &[ChartValue]),
    (columns, no_rows): (Option<&[Column]>, bool),
) -> Vec<Diagnostic> {
    let mut out = check_chart(at, &[rows, across], columns, no_rows);
    let values: Vec<&String> = std::iter::once(value).chain(more_values.iter().map(|v| &v.value)).collect();
    out.extend(check_chart(at, &values, columns, false));
    if values.len() > MAX_CROSSTAB_VALUES {
        out.push(Diagnostic::warning(at, format!("a cross-tab shows at most {MAX_CROSSTAB_VALUES} values in a cell: the other values are left out")));
    }
    out
}

/// A KPI tile's field: known, and a number unless it is counted.
/// A KPI tile's trend: its date field must be in the data, and hold text (where dates are).
fn check_trend(at: &str, trend: &Trend, columns: Option<&[Column]>) -> Option<Diagnostic> {
    let cols = columns?;
    let at = format!("{at}.trend");
    match cols.iter().find(|c| c.name.eq_ignore_ascii_case(&trend.date)) {
        None => {
            let names: Vec<&str> = cols.iter().map(|c| c.name.as_str()).collect();
            Some(Diagnostic::error(at, format!("unknown field `{}` (the data has: {})", trend.date, names.join(", "))))
        }
        Some(c) if c.field_type != FieldType::Text => {
            Some(Diagnostic::warning(at, format!("`{}` holds no dates (dates are text such as 2026-10-31): the tile shows no trend", trend.date)))
        }
        Some(_) => None,
    }
}

/// A range slicer over a field of yes/no values has nothing to keep between.
fn check_range(at: &str, field: &str, display: SlicerDisplay, columns: Option<&[Column]>) -> Option<Diagnostic> {
    let column = columns?.iter().find(|c| c.name.eq_ignore_ascii_case(field))?;
    (display == SlicerDisplay::Range && column.field_type == FieldType::Bool)
        .then(|| Diagnostic::warning(at, format!("`{field}` holds yes/no values: a range needs numbers or dates (show it as a list)")))
}

fn check_kpi_value(at: &str, value: &String, function: AggregateFn, columns: Option<&[Column]>, no_rows: bool) -> Vec<Diagnostic> {
    let mut out: Vec<Diagnostic> = check_chart(at, &[value], columns, no_rows).into_iter().take(1).collect();
    let column = columns.and_then(|cols| cols.iter().find(|c| c.name.eq_ignore_ascii_case(value)));
    if function != AggregateFn::Count && column.is_some_and(|c| matches!(c.field_type, FieldType::Text | FieldType::Bool)) {
        out.push(Diagnostic::warning(at, format!("`{value}` is not numeric: this tile shows nothing (count it instead)")));
    }
    out
}

/// How serious a diagnostic is: an error stops rendering or gives a wrong result, a warning
/// shows something the author probably didn't intend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// A fixed-text barcode whose modules come out narrower than a printer renders, known without
/// rendering (a barcode of a field is checked by the layout, row by row).
fn narrow_barcode(at: &str, el: &Element) -> Option<Diagnostic> {
    let Content::Barcode { symbology, text: Some(text), show_text, ec_level, check, .. } = &el.content else { return None };
    let symbol = reportcraft_barcode::encode_with(*symbology, text, *ec_level, *check).ok()?;
    let module = symbol.module_mm(el.width_mm, reportcraft_barcode::bars_height(symbology.is_linear(), *show_text, el.height_mm));
    (module.is_finite() && module + 1e-6 < reportcraft_barcode::MIN_MODULE_MM).then(|| {
        Diagnostic::warning(
            at,
            format!(
                "the barcode's modules come out {module:.2} mm wide (printers need about {} mm): widen the element or shorten the text",
                reportcraft_barcode::MIN_MODULE_MM
            ),
        )
    })
}

/// One finding of `Report::check`, with where it is (`detail.elements[2]`, `groups[0]`…).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub severity: Severity,
    pub location: String,
    pub message: String,
}

impl Diagnostic {
    pub(crate) fn error(location: impl Into<String>, message: impl Into<String>) -> Self {
        Self { severity: Severity::Error, location: location.into(), message: message.into() }
    }

    pub(crate) fn warning(location: impl Into<String>, message: impl Into<String>) -> Self {
        Self { severity: Severity::Warning, location: location.into(), message: message.into() }
    }
}

impl Report {
    /// Every problem found in the definition, and against the data's columns when given.
    /// Unlike `validate`, it doesn't stop at the first problem and also reports warnings.
    pub fn check(&self, columns: Option<&[Column]>) -> Vec<Diagnostic> {
        self.check_with_datasets(columns, &std::collections::BTreeMap::new())
    }

    /// `check`, with the columns of the named datasets subreports read. When the main data is
    /// given, a subreport whose dataset isn't is an error.
    pub fn check_with_datasets(&self, columns: Option<&[Column]>, datasets: &std::collections::BTreeMap<String, Vec<Column>>) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        if let Err(e) = self.validate() {
            out.push(Diagnostic::error("report", e.to_string()));
        }
        out.extend(self.check_inner(columns, datasets));
        out
    }

    /// Everything `check` finds but what `validate` already said.
    fn check_inner(&self, columns: Option<&[Column]>, datasets: &std::collections::BTreeMap<String, Vec<Column>>) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let results = self.subreport_results();
        if let Some(cols) = columns {
            for (i, f) in self.formulas.iter().enumerate() {
                if cols.iter().any(|c| c.name.eq_ignore_ascii_case(&f.name)) {
                    out.push(Diagnostic::error(format!("formulas[{i}]"), format!("formula `{}` has the name of a data field: rename it", f.name)));
                }
            }
            for r in &results {
                if cols.iter().any(|c| c.name.eq_ignore_ascii_case(&r.name)) {
                    out.push(Diagnostic::error("report", format!("subreport result `{}` has the name of a data field: rename it", r.name)));
                }
            }
        }
        // Named formulas and subreport results are fields like the data's own (numeric as far as
        // checks go).
        let extended: Option<Vec<Column>> = columns.map(|cols| {
            cols.iter()
                .cloned()
                .chain(results.iter().map(|r| Column { name: r.name.clone(), field_type: FieldType::Number }))
                .chain(self.formulas.iter().map(|f| Column { name: f.name.clone(), field_type: FieldType::Number }))
                .collect()
        });
        let columns = extended.as_deref();
        out.extend(check_bookmarks(&self.bookmarks, columns));
        for (i, f) in self.formulas.iter().enumerate() {
            out.extend(self.check_formula(&format!("formulas[{i}]"), &f.expression, columns, false));
            if reportcraft_expr::parse(&f.expression).is_ok_and(|e| e.uses_pages()) {
                out.push(Diagnostic::warning(
                    format!("formulas[{i}]"),
                    "named formulas are computed before the pages: PAGENUMBER() and TOTALPAGES() give #N/A here; use them in a band",
                ));
            }
        }
        let column = |name: &str| columns.map(|cols| cols.iter().find(|c| c.name.eq_ignore_ascii_case(name)));
        let unknown = |name: &str| {
            let names: Vec<&str> = columns.unwrap_or_default().iter().map(|c| c.name.as_str()).collect();
            format!("unknown field `{name}` (the data has: {})", names.join(", "))
        };
        for (i, g) in self.groups.iter().enumerate() {
            if column(&g.field) == Some(None) {
                out.push(Diagnostic::error(format!("groups[{i}]"), unknown(&g.field)));
            }
        }
        for (i, s) in self.sort.iter().enumerate() {
            if column(&s.field) == Some(None) {
                out.push(Diagnostic::error(format!("sort[{i}]"), unknown(&s.field)));
            }
        }
        for (i, p) in self.parameters.iter().enumerate() {
            if self.parameters.iter().take(i).any(|q| q.name == p.name) {
                out.push(Diagnostic::warning(format!("parameters[{i}]"), format!("parameter `{}` is declared twice", p.name)));
            }
        }
        let full_width = self.page.body_width();
        let column_width = self.page.column_width();
        let mut elements = 0usize;
        for (band_name, band) in self.bands() {
            let repeating = band_name == "page_header" || band_name == "page_footer";
            // A page header is drawn before its page is laid out: it totals no rows.
            let no_rows = band_name == "page_header";
            let spans_page = repeating || band_name.starts_with("report_");
            let (width, edge) = if spans_page || self.page.columns <= 1 { (full_width, "the right margin") } else { (column_width, "its column") };
            out.extend(self.check_conditions(&band_name, band, columns, repeating, no_rows));
            for (i, el) in band.elements.iter().enumerate() {
                elements += 1;
                let at = format!("{band_name}.elements[{i}]");
                let right = el.x_mm + el.width_mm;
                // A page fitted to its content grows to hold what reaches past the margin.
                if right > width + 1e-9 && !self.page.fit_to_content {
                    out.push(Diagnostic::warning(&at, format!("extends {:.1} mm past {edge}", right - width)));
                }
                if el.y_mm + el.height_mm > band.height_mm + 1e-9 {
                    out.push(Diagnostic::warning(&at, "extends below its band and may overlap the next one"));
                }
                match &el.content {
                    Content::Field { field } | Content::Aggregate { field, .. } if column(field) == Some(None) => {
                        out.push(Diagnostic::error(&at, unknown(field)));
                    }
                    Content::Barcode { field: Some(field), .. } | Content::Image { field: Some(field), .. } if column(field) == Some(None) => {
                        out.push(Diagnostic::error(&at, unknown(field)));
                    }
                    Content::Chart { chart, category, value, series, more_values, line, x, .. } => {
                        let fields: Vec<&String> =
                            [Some(category), Some(value), series.as_ref(), line.as_ref().map(|l| &l.value), x.as_ref().map(|x| &x.value)]
                                .into_iter()
                                .flatten()
                                .chain(more_values)
                                .collect();
                        out.extend(check_chart(&at, &fields, columns, no_rows));
                        out.extend(check_chart_values(&at, *chart, series.as_deref(), (more_values, line.as_deref(), x.as_deref())));
                    }
                    Content::Kpi { value, function, target, trend, .. } => {
                        out.extend(self.check_kpi(&at, (value, *function, target.as_ref()), columns, no_rows));
                        out.extend(trend.as_ref().and_then(|t| check_trend(&at, t, columns)));
                    }
                    Content::Slicer { field, display, .. } => {
                        out.extend(check_chart(&at, &[field], columns, false));
                        out.extend(check_range(&at, field, *display, columns));
                    }
                    Content::Crosstab { rows, columns: across, value, more_values, .. } => {
                        out.extend(check_crosstab(&at, (rows, across), (value, more_values), (columns, no_rows)));
                    }
                    Content::Aggregate { .. } if no_rows => {
                        out.push(Diagnostic::warning(&at, PAGE_HEADER_TOTALS));
                    }
                    Content::Aggregate { function: AggregateFn::Sum | AggregateFn::Avg | AggregateFn::Min | AggregateFn::Max, field } => {
                        if let Some(Some(c)) = column(field)
                            && matches!(c.field_type, FieldType::Text | FieldType::Bool)
                        {
                            out.push(Diagnostic::warning(&at, format!("`{field}` is not numeric: this total shows nothing")));
                        }
                    }
                    Content::Field { field } => {
                        if let (Some(Some(c)), Some(format)) = (column(field), &el.format)
                            && let Some(problem) = format_misfit(format, c)
                        {
                            out.push(Diagnostic::warning(&at, problem));
                        }
                    }
                    Content::Formula { expression } => out.extend(self.check_formula(&at, expression, columns, no_rows)),
                    Content::Parameter { name } if !self.parameters.iter().any(|p| &p.name == name) => {
                        out.push(Diagnostic::warning(
                            &at,
                            format!("parameter `{name}` is not declared: it shows only a value passed when rendering"),
                        ));
                    }
                    _ => {}
                }
            }
        }
        let repeated: f64 = self.groups.iter().filter(|g| g.repeat_header).map(|g| g.header.height_mm).sum();
        let body = self.page.size().1 - 2.0 * self.page.margin_mm - self.page_header.height_mm - self.page_footer.height_mm;
        if repeated > 0.0 && repeated + self.detail.height_mm > body {
            out.push(Diagnostic::warning("groups", "repeated group headers leave no room for a detail row on a page"));
        }
        out.extend(self.check_rows_kept());
        if locale_style(&self.locale).is_none() {
            out.push(Diagnostic::warning("locale", format!("unknown locale `{}`: numbers and dates are written as in `en`", self.locale)));
        }
        if elements == 0 {
            out.push(Diagnostic::warning("report", "the report has no elements: every page is blank"));
        }
        out.extend(self.check_subreports(columns, datasets));
        out
    }

    /// Groups' `min_rows` that do nothing.
    fn check_rows_kept(&self) -> Vec<Diagnostic> {
        let across = self.page.columns > 1 && self.page.column_order == ColumnOrder::Across;
        let mut out = Vec::new();
        for (i, g) in self.groups.iter().enumerate() {
            match g.min_rows {
                Some(1) => out.push(Diagnostic::warning(format!("groups[{i}].min_rows"), "one row is always together: this does nothing")),
                Some(_) if across => {
                    out.push(Diagnostic::warning(format!("groups[{i}].min_rows"), "labels across keep no rows together: this is ignored"));
                }
                _ => {}
            }
        }
        out
    }

    /// A band's `visible_if` and page breaks, and its elements' `visible_if`.
    fn check_conditions(&self, band_name: &str, band: &Band, columns: Option<&[Column]>, repeating: bool, no_rows: bool) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        if let Some(c) = &band.visible_if {
            out.extend(self.check_formula(&format!("{band_name}.visible_if"), c, columns, no_rows));
        }
        for (what, breaks) in [("page_break_before_if", &band.page_break_before_if), ("page_break_after_if", &band.page_break_after_if)] {
            match breaks {
                Some(_) if repeating => {
                    out.push(Diagnostic::warning(format!("{band_name}.{what}"), "page headers and footers never break the page: this is ignored"));
                }
                Some(c) => out.extend(self.check_formula(&format!("{band_name}.{what}"), c, columns, false)),
                None => {}
            }
        }
        if band.hide_on_first_page && !repeating {
            out.push(Diagnostic::warning(
                format!("{band_name}.hide_on_first_page"),
                "only page headers and footers skip the first page: this is ignored",
            ));
        }
        if band.keep_with_next && (repeating || band_name == "report_footer" || band_name.ends_with(".footer")) {
            out.push(Diagnostic::warning(
                format!("{band_name}.keep_with_next"),
                "only group headers, the detail band and the report header keep with what follows: this is ignored",
            ));
        }
        let shows_data = |c: &Content| {
            matches!(c, Content::Field { .. } | Content::Formula { .. } | Content::Aggregate { .. } | Content::Parameter { .. })
                || matches!(c, Content::Barcode { field: Some(_), .. } | Content::Image { field: Some(_), .. })
                || matches!(
                    c,
                    Content::Chart { .. } | Content::Crosstab { .. } | Content::Subreport { .. } | Content::Kpi { .. } | Content::Slicer { .. }
                )
        };
        if band.hide_when_blank && !band.elements.iter().any(|e| shows_data(&e.content)) {
            out.push(Diagnostic::warning(
                format!("{band_name}.hide_when_blank"),
                "the band shows no field, formula, total, chart or subreport, so it is never blank: this is ignored",
            ));
        }
        if band.fill_rows && (band_name != "detail" || band.rows_per_page.is_none() || self.page.columns > 1) {
            out.push(Diagnostic::warning(
                format!("{band_name}.fill_rows"),
                "blank rows fill the page on the detail band of a one-column page, up to its rows per page: this is ignored",
            ));
        }
        if band.rows_per_page.is_some() && band_name != "detail" {
            out.push(Diagnostic::warning(format!("{band_name}.rows_per_page"), "only the detail band counts its rows per page: this is ignored"));
        }
        for (i, el) in band.elements.iter().enumerate() {
            for (what, c) in [
                ("visible_if", &el.visible_if),
                ("color_formula", &el.color_formula),
                ("background_formula", &el.background_formula),
                ("bold_if", &el.bold_if),
            ] {
                if let Some(c) = c {
                    out.extend(self.check_formula(&format!("{band_name}.elements[{i}].{what}"), c, columns, no_rows));
                }
            }
            out.extend(narrow_barcode(&format!("{band_name}.elements[{i}]"), el));
        }
        out
    }

    /// A formula's fields against the data, its parameters against the declarations; `no_rows`
    /// in a band that totals no rows (the page header).
    /// A KPI tile's value against the data, and its target formula as a formula of its band.
    fn check_kpi(
        &self,
        at: &str,
        (value, function, target): (&String, AggregateFn, Option<&Target>),
        columns: Option<&[Column]>,
        no_rows: bool,
    ) -> Vec<Diagnostic> {
        let mut out = check_kpi_value(at, value, function, columns, no_rows);
        if let Some(Target::Formula(f)) = target {
            out.extend(self.check_formula(&format!("{at}.target"), f, columns, no_rows));
        }
        out
    }

    fn check_formula(&self, at: &str, expression: &str, columns: Option<&[Column]>, no_rows: bool) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let expr = match reportcraft_expr::parse(expression) {
            Ok(e) => e,
            Err(e) => return vec![Diagnostic::error(at, format!("formula: {e}"))],
        };
        if let Some(cols) = columns {
            let column = |name: &str| reportcraft_expr::field_candidates(name).find_map(|n| cols.iter().find(|c| c.name.eq_ignore_ascii_case(n)));
            for name in expr.fields() {
                if column(name).is_none() {
                    let names: Vec<&str> = cols.iter().map(|c| c.name.as_str()).collect();
                    out.push(Diagnostic::error(at, format!("formula: unknown field `{name}` (the data has: {})", names.join(", "))));
                }
            }
            for (name, what) in expr.numeric_uses() {
                if column(name).is_some_and(|c| c.field_type == FieldType::Text) {
                    out.push(Diagnostic::warning(
                        at,
                        format!("formula: `{name}` is a text field, and `{what}` needs a number: words and dates there give #VALUE! (or nothing to total); numbers written as text are fine"),
                    ));
                }
            }
        }
        for name in expr.params() {
            if !self.parameters.iter().any(|p| p.name == name || name.strip_suffix(".from").or(name.strip_suffix(".to")) == Some(p.name.as_str())) {
                out.push(Diagnostic::warning(
                    at,
                    format!("formula: parameter `{name}` is not declared: PARAM gives a blank unless a value is passed"),
                ));
            }
        }
        if no_rows && expr.summarises_band() {
            out.push(Diagnostic::warning(at, PAGE_HEADER_TOTALS));
        }
        out
    }

    /// Each subreport against its dataset, and its links against both sides.
    fn check_subreports(&self, columns: Option<&[Column]>, datasets: &std::collections::BTreeMap<String, Vec<Column>>) -> Vec<Diagnostic> {
        let mut out = Vec::new();
        let has = |cols: &[Column], name: &str| cols.iter().any(|c| c.name.eq_ignore_ascii_case(name));
        for (band_name, band) in self.bands() {
            for (i, el) in band.elements.iter().enumerate() {
                let Content::Subreport { report, dataset, links, results, .. } = &el.content else { continue };
                let at = format!("{band_name}.elements[{i}]");
                let child = datasets.get(dataset).map(Vec::as_slice);
                for (k, r) in results.iter().enumerate() {
                    let known = child.is_none_or(|c| has(c, &r.field)) || report.formulas.iter().any(|f| f.name.eq_ignore_ascii_case(&r.field));
                    if !known {
                        out.push(Diagnostic::error(format!("{at}.results[{k}]"), format!("unknown field `{}` in dataset `{dataset}`", r.field)));
                    }
                }
                if columns.is_some() && child.is_none() {
                    out.push(Diagnostic::error(&at, format!("dataset `{dataset}` is not loaded: load it with \"dataset\": \"{dataset}\"")));
                }
                for (k, link) in links.iter().enumerate() {
                    if columns.is_some_and(|c| !has(c, &link.parent)) {
                        out.push(Diagnostic::error(format!("{at}.links[{k}]"), format!("unknown field `{}` in the main data", link.parent)));
                    }
                    if child.is_some_and(|c| !has(c, &link.child)) {
                        out.push(Diagnostic::error(format!("{at}.links[{k}]"), format!("unknown field `{}` in dataset `{dataset}`", link.child)));
                    }
                }
                if report.data.is_some() {
                    out.push(Diagnostic::warning(
                        &at,
                        format!("a subreport's own `data` is not used: put its query in the main report's `data.datasets`, named `{dataset}`"),
                    ));
                }
                for d in report.check_inner(child, datasets) {
                    out.push(Diagnostic { location: format!("{at}.report.{}", d.location), ..d });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_json() {
        let mut r = Report::new("Test");
        r.detail = Band {
            height_mm: 6.0,
            elements: vec![Element {
                x_mm: 0.0,
                y_mm: 0.0,
                width_mm: 40.0,
                height_mm: 5.0,
                style: TextStyle::default(),
                content: Content::Field { field: "name".into() },
                format: Some(Format::Number { decimals: 2, grouping: true }),
                visible_if: None,
                background_formula: None,
                color_formula: None,
                can_grow: false,
                flow: None,
                bold_if: None,
            }],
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
        let back = Report::from_json(&r.to_json().unwrap()).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn data_bindings_name_a_connection_and_are_checked() {
        let mut r = Report::new("Bound");
        assert!(!r.to_json().unwrap().contains("\"data\""), "absent, not null");
        let query = |name: &str| DatasetQuery { name: name.into(), query: "SELECT 1".into() };
        r.data = Some(DataBinding { connection: "odoo-prod".into(), query: "SELECT * FROM sale_order".into(), datasets: vec![query("lines")] });
        let back = Report::from_json(&r.to_json().unwrap()).unwrap();
        assert_eq!(back, r);
        let bad = |d: DataBinding| {
            let mut r = r.clone();
            r.data = Some(d);
            r.validate().unwrap_err().to_string()
        };
        let ok = r.data.clone().unwrap();
        assert!(bad(DataBinding { connection: "host=db password=x".into(), ..ok.clone() }).contains("connection name"));
        assert!(bad(DataBinding { query: "  ".into(), ..ok.clone() }).contains("empty"));
        assert!(bad(DataBinding { datasets: vec![query("lines"), query("lines")], ..ok.clone() }).contains("two queries"));
        assert!(bad(DataBinding { datasets: vec![query("a b")], ..ok.clone() }).contains("letters"));
        assert!(bad(DataBinding { query: "x".repeat(MAX_QUERY_BYTES + 1), ..ok }).contains("1 MiB"));
    }

    #[test]
    fn check_reports_every_problem_with_its_location() {
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let columns = [col("branch", FieldType::Text), col("amount", FieldType::Number)];
        let el = |x: f64, w: f64, content: Content| Element {
            x_mm: x,
            y_mm: 0.0,
            width_mm: w,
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
        };
        let mut r = Report::new("t");
        r.groups.push(Group {
            field: "region".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band::default(),
            footer: Band::default(),
            restart_page_numbers: false,
            min_rows: None,
        });
        r.sort.push(SortKey { field: "amount".into(), descending: false });
        r.page_header = Band {
            height_mm: 6.0,
            elements: vec![el(0.0, 20.0, Content::Field { field: "branch".into() })],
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
            height_mm: 4.0,
            elements: vec![
                el(0.0, 30.0, Content::Field { field: "nope".into() }),
                el(170.0, 20.0, Content::Aggregate { function: AggregateFn::Sum, field: "branch".into() }),
                el(0.0, 10.0, Content::Parameter { name: "period".into() }),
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
        let found = r.check(Some(&columns));
        let at = |loc: &str, sev| found.iter().any(|d| d.location == loc && d.severity == sev);
        assert!(at("groups[0]", Severity::Error));
        assert!(!found.iter().any(|d| d.location == "sort[0]"), "a known sort field is fine");
        assert!(!at("page_header.elements[0]", Severity::Warning), "a page header reads its page's first row");
        assert!(at("detail.elements[0]", Severity::Error));
        assert_eq!(found.iter().filter(|d| d.location == "detail.elements[1]").count(), 3, "past the margin, below its band, a text total");
        assert!(at("detail.elements[2]", Severity::Warning));
        assert_eq!(found.iter().filter(|d| d.message.contains("below its band")).count(), 3);
        // Without data, only the definition itself is checked.
        assert!(!r.check(None).iter().any(|d| d.message.contains("unknown field")));
        assert!(Report::new("blank").check(None).iter().any(|d| d.message.contains("blank")));
    }

    #[test]
    fn text_fields_used_as_numbers_are_flagged() {
        let mut r = Report::new("t");
        let formula = |name: &str, expression: &str| FormulaField { name: name.into(), expression: expression.into() };
        r.formulas = vec![
            formula("doubled", "[branch] * 2"),
            formula("next_day", "[when] + 1"),
            formula("total", "SUM([branch])"),
            formula("rounded", "ROUND([amount], 1) * 2 + [doubled] * 2"),
            formula("many", "-[branch] + ABS([branch]) * [branch]"),
            formula("label", "[branch] & \" \" & UPPER([branch])"),
        ];
        let columns = [
            Column { name: "branch".into(), field_type: FieldType::Text },
            Column { name: "when".into(), field_type: FieldType::Text },
            Column { name: "amount".into(), field_type: FieldType::Number },
        ];
        let found = r.check(Some(&columns));
        let flagged: Vec<&str> = found
            .iter()
            .filter(|d| d.message.contains("needs a number"))
            .map(|d| if d.severity == Severity::Warning { d.location.as_str() } else { "error" })
            .collect();
        // One warning per text field and formula; dates move with +; formulas and numbers are fine.
        assert_eq!(flagged, ["formulas[0]", "formulas[2]", "formulas[4]"], "{found:?}");
        assert!(found.iter().any(|d| d.message.contains("`branch` is a text field, and `SUM` needs a number")));
        assert!(r.check(None).iter().all(|d| !d.message.contains("needs a number")), "only against the data");
    }

    #[test]
    fn formats_are_validated_and_checked() {
        let el = |content: Content, format: Format| Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 10.0,
            height_mm: 4.0,
            style: TextStyle::default(),
            content,
            format: Some(format),
            visible_if: None,
            background_formula: None,
            color_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        };
        let mut r = Report::new("t");
        r.locale = "xx-YY".into();
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Field { field: "name".into() }, Format::Number { decimals: 2, grouping: true })],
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
        let columns = [Column { name: "name".into(), field_type: FieldType::Text }];
        let found = r.check(Some(&columns));
        assert!(found.iter().any(|d| d.location == "locale" && d.severity == Severity::Warning));
        assert!(found.iter().any(|d| d.message.contains("number format won't apply")));
        r.detail.elements = vec![el(Content::Text { text: "x".into() }, Format::Date { pattern: Some("%Q".into()), from: None })];
        assert!(r.validate().is_err(), "unknown strftime directive");
        r.detail.elements = vec![el(Content::Text { text: "x".into() }, Format::Percent { decimals: 11 })];
        assert!(r.validate().is_err(), "too many decimals");
        r.detail.elements = vec![el(Content::Text { text: "x".into() }, Format::Text { case: None, prefix: "x".repeat(201), suffix: String::new() })];
        assert!(r.validate().is_err(), "a prefix too long");
        r.detail.elements = vec![el(Content::Field { field: "rate".into() }, Format::Boolean { true_text: Some("✓".into()), false_text: None })];
        assert!(r.validate().is_ok());
        let found = r.check(Some(&[Column { name: "rate".into(), field_type: FieldType::Number }]));
        assert!(found.iter().any(|d| d.message.contains("yes/no format won't apply")), "{found:?}");
        assert!(r.check(Some(&[Column { name: "rate".into(), field_type: FieldType::Bool }])).iter().all(|d| !d.message.contains("yes/no")));
        // Dates stored as numbers need `from`; text dates don't.
        r.detail.elements = vec![el(Content::Field { field: "at".into() }, Format::Date { pattern: None, from: None })];
        let at = |t| [Column { name: "at".into(), field_type: t }];
        assert!(r.check(Some(&at(FieldType::Integer))).iter().any(|d| d.message.contains("`from`: unix")));
        assert!(r.check(Some(&at(FieldType::Text))).iter().all(|d| !d.message.contains("`from`")));
        r.detail.elements = vec![el(Content::Field { field: "at".into() }, Format::Date { pattern: None, from: Some(DateNumber::Unix) })];
        assert!(r.check(Some(&at(FieldType::Integer))).iter().all(|d| !d.message.contains("`from`")));
        assert!(r.check(Some(&at(FieldType::Text))).iter().any(|d| d.message.contains("holds text")));
        assert_eq!(serde_json::to_value(&r.detail.elements[0].format).unwrap()["from"], "unix");
        let read: Format = serde_json::from_str(r#"{"kind": "text", "case": "title", "suffix": " kg"}"#).unwrap();
        assert_eq!(read, Format::Text { case: Some(TextCase::Title), prefix: String::new(), suffix: " kg".into() });
        assert_eq!(serde_json::to_string(&Format::Boolean { true_text: None, false_text: None }).unwrap(), r#"{"kind":"boolean"}"#);
        assert!(date_pattern_is_valid("%d/%m/%Y %H:%M") && !date_pattern_is_valid("%"));
    }

    #[test]
    fn paper_sizes_orientation_and_columns() {
        let a4l = PageSetup::paper(Paper::A4, Orientation::Landscape);
        assert_eq!(a4l.size(), (297.0, 210.0));
        let custom = PageSetup { width_mm: 100.0, height_mm: 50.0, orientation: Orientation::Landscape, ..PageSetup::default() };
        assert_eq!(custom.size(), (100.0, 50.0), "already landscape");
        let tall = PageSetup { orientation: Orientation::Landscape, ..PageSetup::default() };
        assert_eq!(tall.size(), (297.0, 210.0), "default A4 turned");
        let cols = PageSetup { columns: 3, column_gap_mm: 5.0, ..PageSetup::paper(Paper::A4, Orientation::Portrait) };
        assert!((cols.column_width() - (180.0 - 10.0) / 3.0).abs() < 1e-9);
        let read: PageSetup = serde_json::from_str(r#"{"paper":"Letter","orientation":"landscape","margin_mm":10}"#).unwrap();
        assert_eq!(read.size(), (279.4, 215.9));
        let mut r = Report::new("t");
        r.page.columns = 0;
        assert!(r.validate().is_err());
        r.page.columns = 4;
        r.page.column_gap_mm = 100.0;
        assert!(r.validate().is_err(), "the gap leaves no room");
        r.page = PageSetup { fit_to_content: true, columns: 2, ..PageSetup::default() };
        assert!(r.validate().is_err(), "a fitted page has one column");
        r.page.columns = 1;
        assert!(r.validate().is_ok());
        assert_eq!(serde_json::to_value(r.page).unwrap()["fit_to_content"], true);
        assert!(serde_json::to_value(PageSetup::default()).unwrap().get("fit_to_content").is_none(), "left out when off");
    }

    #[test]
    fn colours_and_line_widths_are_checked() {
        assert!(color_is_valid("#abc") && color_is_valid("#A1B2C3"));
        for bad in ["abc", "#ab", "#abcd", "#12345g", "red", "#123456\"", ""] {
            assert!(!color_is_valid(bad), "{bad}");
        }
        let el = |content: Content| Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 10.0,
            height_mm: 0.0,
            style: TextStyle::default(),
            content,
            format: None,
            visible_if: None,
            background_formula: None,
            color_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        };
        let mut r = Report::new("t");
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![el(Content::Line { thickness_mm: 0.3, color: "#000".into() })],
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
        assert!(r.validate().is_ok());
        r.detail.elements = vec![el(Content::Line { thickness_mm: 0.3, color: "black".into() })];
        assert!(r.validate().is_err());
        r.detail.elements = vec![el(Content::Rect { border_mm: f64::NAN, border_color: "#000".into(), fill: None })];
        assert!(r.validate().is_err());
        r.detail.elements = vec![el(Content::Rect { border_mm: 0.2, border_color: "#000".into(), fill: Some("url(x)".into()) })];
        assert!(r.validate().is_err());
        let read: Content = serde_json::from_str(r#"{"kind":"line"}"#).unwrap();
        assert_eq!(read, Content::Line { thickness_mm: 0.3, color: "#000000".into() });
    }

    #[test]
    fn refuses_newer_format_and_bad_geometry() {
        let mut r = Report::new("x");
        r.format_version = FORMAT_VERSION + 1;
        assert!(matches!(Report::from_json(&r.to_json().unwrap()), Err(Error::Unsupported(_))));
        let mut r = Report::new("x");
        r.detail.height_mm = f64::NAN;
        assert!(r.validate().is_err());
        let mut r = Report::new("x");
        r.detail.height_mm = 1_000.0;
        assert!(r.validate().is_err());
        // An element's box needs a width and finite edges.
        let json = r#"{"format_version": 1, "title": "x", "detail": {"height_mm": 5, "elements": [
            {"x_mm": 0, "y_mm": 0, "width_mm": 20, "height_mm": 5, "content": {"kind": "text", "text": "a"},
             "flow": {"row": 1, "x_mm": 0, "width_mm": 0}}]}}"#;
        assert!(Report::from_json(json).unwrap_err().to_string().contains("box"));
        let mut r: Report = serde_json::from_str(json).unwrap();
        assert!(r.detail.elements[0].flow.is_some_and(|f| !f.grows));
        r.detail.elements[0].flow = Some(Flow { row: 1, x_mm: 0.0, width_mm: 20.0, grows: true });
        assert!(r.validate().is_ok());
        assert!(r.to_json().unwrap().contains(r#""grows": true"#));
    }

    #[test]
    fn subreports_are_checked_against_their_dataset() {
        let child = |content: Content| {
            let mut c = Report::new("child");
            c.detail = Band {
                height_mm: 5.0,
                elements: vec![Element {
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
                }],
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
            c
        };
        let parent = |sub: Report, links: Vec<SubreportLink>, band: &str| {
            let mut r = Report::new("p");
            let el = Element {
                x_mm: 0.0,
                y_mm: 0.0,
                width_mm: 100.0,
                height_mm: 5.0,
                style: TextStyle::default(),
                format: None,
                content: Content::Subreport {
                    report: Box::new(sub),
                    dataset: "lines".into(),
                    links,
                    hide_when_empty: true,
                    repeat_header: false,
                    results: Vec::new(),
                },
                visible_if: None,
                background_formula: None,
                color_formula: None,
                can_grow: false,
                flow: None,
                bold_if: None,
            };
            let b = Band {
                height_mm: 10.0,
                elements: vec![el],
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
            if band == "page_header" {
                r.page_header = b
            } else {
                r.detail = b
            }
            r
        };
        let link = vec![SubreportLink { parent: "id".into(), child: "order_id".into() }];
        let ok = parent(child(Content::Field { field: "item".into() }), link.clone(), "detail");
        let main = [Column { name: "id".into(), field_type: FieldType::Integer }];
        let mut sets = std::collections::BTreeMap::new();
        sets.insert(
            "lines".to_owned(),
            vec![Column { name: "order_id".into(), field_type: FieldType::Integer }, Column { name: "item".into(), field_type: FieldType::Text }],
        );
        assert!(ok.check_with_datasets(Some(&main), &sets).iter().all(|d| d.severity != Severity::Error));
        let typo = parent(child(Content::Field { field: "itme".into() }), link.clone(), "detail").check_with_datasets(Some(&main), &sets);
        assert!(typo.iter().any(|d| d.location == "detail.elements[0].report.detail.elements[0]" && d.message.contains("itme")), "{typo:?}");
        let bad_link =
            parent(child(Content::Text { text: "x".into() }), vec![SubreportLink { parent: "nope".into(), child: "order_id".into() }], "detail");
        assert!(bad_link.check_with_datasets(Some(&main), &sets).iter().any(|d| d.location.ends_with("links[0]")));
        assert!(ok.check_with_datasets(Some(&main), &Default::default()).iter().any(|d| d.message.contains("not loaded")));
        assert!(parent(child(Content::Text { text: "x".into() }), vec![], "page_header").validate().is_err(), "not in page headers");
        // Results handed to the parent: fields of the parent, checked against the dataset.
        let with_results = |results: Vec<SubreportResult>| {
            let mut r = ok.clone();
            if let Content::Subreport { results: slot, .. } = &mut r.detail.elements[0].content {
                *slot = results;
            }
            r
        };
        let result = |name: &str, field: &str| SubreportResult { name: name.into(), function: AggregateFn::Count, field: field.into() };
        let mut counted = with_results(vec![result("lines", "item")]);
        counted.report_footer.height_mm = 5.0;
        counted.report_footer.elements =
            vec![Element { content: Content::Aggregate { function: AggregateFn::Sum, field: "lines".into() }, ..ok.detail.elements[0].clone() }];
        let found = counted.check_with_datasets(Some(&main), &sets);
        assert!(found.iter().all(|d| d.severity != Severity::Error), "a result is a field of the parent: {found:?}");
        let json = counted.to_json().unwrap();
        assert!(json.contains(r#""results": ["#) && Report::from_json(&json).unwrap() == counted);
        let typo = with_results(vec![result("lines", "itme")]).check_with_datasets(Some(&main), &sets);
        assert!(typo.iter().any(|d| d.location == "detail.elements[0].results[0]" && d.message.contains("itme")), "{typo:?}");
        let clash = with_results(vec![result("id", "item")]).check_with_datasets(Some(&main), &sets);
        assert!(clash.iter().any(|d| d.message.contains("name of a data field")), "{clash:?}");
        assert!(with_results(vec![result("n", "item"), result("N", "item")]).validate().is_err(), "names are unique");
        assert!(with_results(vec![result("1n", "item")]).validate().is_err());
        let mut by_formula = with_results(vec![result("n", "item")]);
        by_formula.formulas.push(FormulaField { name: "key".into(), expression: "[id] * 1".into() });
        assert!(by_formula.validate().is_ok());
        if let Content::Subreport { links, .. } = &mut by_formula.detail.elements[0].content {
            links[0].parent = "key".into();
        }
        assert!(by_formula.validate().unwrap_err().to_string().contains("linked by data fields"));
        assert!(parent(child(Content::PageNumber), vec![], "detail").validate().is_err(), "page numbers stay in the main report");
        let deep = parent(parent(parent(child(Content::Text { text: "x".into() }), vec![], "detail"), vec![], "detail"), vec![], "detail");
        assert!(deep.validate().unwrap_err().to_string().contains("nest"));
        assert!(parent(parent(child(Content::Text { text: "x".into() }), vec![], "detail"), vec![], "detail").validate().is_ok(), "two levels");
    }

    #[test]
    fn formulas_are_validated_and_checked() {
        let formula = |name: &str, expression: &str| FormulaField { name: name.into(), expression: expression.into() };
        let mut r = Report::new("t");
        r.formulas = vec![formula("net", "[gross] - [tax]"), formula("gross", "[price] * [qty]"), formula("tax", "[gross] * 0.2")];
        assert_eq!(r.formula_order().unwrap(), [1, 2, 0], "each after what it reads");
        r.formulas.push(formula("a", "[b] + 1"));
        r.formulas.push(formula("b", "[A] + 1"));
        assert!(r.validate().unwrap_err().to_string().contains("circle: a, b"));
        r.formulas.truncate(3);
        r.formulas.push(formula("Net", "1"));
        assert!(r.validate().unwrap_err().to_string().contains("twice"));
        r.formulas.pop();
        r.formulas.push(formula("1st", "1"));
        assert!(r.validate().is_err(), "bad name");
        r.formulas.pop();
        // Totals over the row's group are fine; running totals follow the layout and aren't.
        r.formulas.push(formula("share", "[net] / SUM([net])"));
        assert!(r.validate().is_ok());
        r.formulas.pop();
        r.formulas.push(formula("line", "RUNNINGCOUNT([net])"));
        assert!(r.validate().unwrap_err().to_string().contains("formula element"));
        r.formulas.pop();
        // A total over groups made by a formula that reads that total: a circle.
        r.formulas.push(formula("band", "IF([net] > AVERAGE([net]), \"high\", \"low\")"));
        r.groups.push(Group {
            field: "band".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            restart_page_numbers: false,
            min_rows: None,
            header: Band::default(),
            footer: Band::default(),
        });
        assert!(r.validate().unwrap_err().to_string().contains("circle: band"));
        r.groups.clear();
        r.formulas.pop();
        r.formulas.push(formula("broken", "ROUND([net])"));
        assert!(r.validate().unwrap_err().to_string().contains("formulas[3] `broken`: ROUND takes 2 arguments"));
        r.formulas.pop();
        assert!(r.validate().is_ok());

        let el = |expression: &str| Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 20.0,
            height_mm: 4.0,
            style: TextStyle::default(),
            content: Content::Formula { expression: expression.into() },
            format: None,
            visible_if: None,
            background_formula: None,
            color_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        };
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![el("[net] / SUM([gross]) & PARAM(\"who\")"), el("[qty] + [nope]"), el("1 +")],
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
            elements: vec![el("[price]")],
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
        assert!(r.validate().unwrap_err().to_string().contains("detail: formula `1 +`"));
        let columns = [Column { name: "price".into(), field_type: FieldType::Number }, Column { name: "qty".into(), field_type: FieldType::Integer }];
        let found = r.check(Some(&columns));
        let has = |loc: &str, sev, text: &str| found.iter().any(|d| d.location == loc && d.severity == sev && d.message.contains(text));
        assert!(has("detail.elements[0]", Severity::Warning, "parameter `who`"), "{found:?}");
        assert!(!found.iter().any(|d| d.location == "detail.elements[0]" && d.severity == Severity::Error), "formula names are fields: {found:?}");
        assert!(has("detail.elements[1]", Severity::Error, "unknown field `nope`"));
        assert!(has("detail.elements[2]", Severity::Error, "ends"));
        assert!(!found.iter().any(|d| d.location.starts_with("page_footer")), "a page footer reads its page's rows: {found:?}");
        r.page_header =
            Band { height_mm: 5.0, elements: vec![el("SUM([price])"), el("RUNNINGSUM([price], \"report\") - [price]")], ..Band::default() };
        let found = r.check(Some(&columns));
        let has = |loc: &str, sev, text: &str| found.iter().any(|d| d.location == loc && d.severity == sev && d.message.contains(text));
        assert!(has("page_header.elements[0]", Severity::Warning, "put page totals in the page footer"), "{found:?}");
        assert!(!found.iter().any(|d| d.location == "page_header.elements[1]"), "brought forward: {found:?}");
        let clash = [Column { name: "NET".into(), field_type: FieldType::Number }, Column { name: "price".into(), field_type: FieldType::Number }];
        assert!(r.check(Some(&clash)).iter().any(|d| d.location == "formulas[0]" && d.message.contains("name of a data field")));
        let read: Report = serde_json::from_str(&r.to_json().unwrap()).unwrap();
        assert_eq!(read, r);
    }

    #[test]
    fn conditions_are_validated_and_checked() {
        let text = Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 20.0,
            height_mm: 4.0,
            style: TextStyle::default(),
            content: Content::Text { text: "x".into() },
            format: None,
            visible_if: Some("[qty] > 1".into()),
            background_formula: None,
            color_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        };
        let mut r = Report::new("t");
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![text.clone()],
            visible_if: Some("[nope] > 0".into()),
            page_break_before_if: Some("[qty] = 0".into()),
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
            elements: Vec::new(),
            visible_if: Some("[qty] > 0".into()),
            page_break_before_if: Some("TRUE".into()),
            keep_with_next: false,
            can_shrink: false,
            page_break_after_if: Some("TRUE".into()),
            rows_per_page: Some(3),
            hide_on_first_page: false,
            hide_when_blank: false,
            fill_rows: false,
        };
        let columns = [Column { name: "qty".into(), field_type: FieldType::Integer }];
        let found = r.check(Some(&columns));
        let has = |loc: &str, sev, text: &str| found.iter().any(|d| d.location == loc && d.severity == sev && d.message.contains(text));
        assert!(has("detail.visible_if", Severity::Error, "unknown field `nope`"), "{found:?}");
        assert!(!found.iter().any(|d| d.location.starts_with("detail.page_break") || d.location.starts_with("detail.elements[0].visible_if")));
        assert!(!found.iter().any(|d| d.location == "page_footer.visible_if"), "it reads the page's last row");
        assert!(has("page_footer.page_break_before_if", Severity::Warning, "ignored"));
        assert!(has("page_footer.page_break_after_if", Severity::Warning, "ignored"));
        assert!(has("page_footer.rows_per_page", Severity::Warning, "only the detail band"));
        assert!(!found.iter().any(|d| d.location.ends_with("hide_when_blank")));
        r.page_footer.hide_when_blank = true;
        assert!(r.check(Some(&columns)).iter().any(|d| d.location == "page_footer.hide_when_blank" && d.message.contains("never blank")));
        r.page_footer.hide_when_blank = false;
        assert!(!found.iter().any(|d| d.location.ends_with("keep_with_next")));
        r.page_footer.keep_with_next = true;
        r.detail.keep_with_next = true;
        let found = r.check(Some(&columns));
        assert!(found.iter().any(|d| d.location == "page_footer.keep_with_next" && d.message.contains("ignored")), "{found:?}");
        assert!(!found.iter().any(|d| d.location == "detail.keep_with_next"));
        r.detail.page_break_after_if = Some("[qty] = ".into());
        assert!(r.validate().unwrap_err().to_string().contains("detail: page_break_after_if"));
        r.detail.page_break_after_if = Some("[qty] = 0".into());
        r.detail.rows_per_page = Some(0);
        assert!(r.validate().unwrap_err().to_string().contains("rows per page"));
        r.detail.rows_per_page = Some(25);
        assert!(r.check(Some(&columns)).iter().all(|d| !d.location.starts_with("detail.page_break_after") && d.location != "detail.rows_per_page"));
        // Blank rows need the detail band's rows per page, on a page of one column.
        r.detail.fill_rows = true;
        assert!(r.check(None).iter().all(|d| d.location != "detail.fill_rows"));
        r.page.columns = 2;
        assert!(r.check(None).iter().any(|d| d.location == "detail.fill_rows"));
        r.page.columns = 1;
        r.page_footer.fill_rows = true;
        assert!(r.check(None).iter().any(|d| d.location == "page_footer.fill_rows"));
        r.page_footer.fill_rows = false;
        r.detail.fill_rows = false;
        r.detail.hide_on_first_page = true;
        r.page_footer.hide_on_first_page = true;
        let found = r.check(Some(&columns));
        assert!(found.iter().any(|d| d.location == "detail.hide_on_first_page" && d.message.contains("only page headers and footers")));
        assert!(!found.iter().any(|d| d.location == "page_footer.hide_on_first_page"));
        r.detail.hide_on_first_page = false;
        r.detail.page_break_before_if = Some("[qty] >".into());
        assert!(r.validate().unwrap_err().to_string().contains("detail: page_break_before_if `[qty] >`"));
        r.detail.page_break_before_if = None;
        r.detail.elements = vec![Element { visible_if: Some("IF(".into()), ..text }];
        assert!(r.validate().unwrap_err().to_string().contains("element visible_if"));
        let read: Band = serde_json::from_str(r#"{"height_mm": 5, "visible_if": "[qty] > 1"}"#).unwrap();
        assert_eq!(read.visible_if.as_deref(), Some("[qty] > 1"));
        assert!(!serde_json::to_string(&Band::default()).unwrap().contains("visible_if"), "absent when unset");
    }

    #[test]
    fn colours_read_short_and_long_forms_and_save_long() {
        let style: TextStyle = serde_json::from_str(r##"{"color": "#c00", "background": "#FFEECC"}"##).unwrap();
        assert_eq!(style.color, Some(Color(0xcc, 0, 0)));
        assert_eq!(style.background, Some(Color(0xff, 0xee, 0xcc)));
        assert_eq!(serde_json::to_string(&style.color).unwrap(), r##""#cc0000""##);
        assert!(serde_json::from_str::<TextStyle>(r#"{"color": "red"}"#).is_err());
        assert!(!serde_json::to_string(&TextStyle::default()).unwrap().contains("color"), "absent when unset");
        let mut r = Report::new("t");
        let el = Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 20.0,
            height_mm: 4.0,
            style: TextStyle::default(),
            content: Content::Text { text: "x".into() },
            format: None,
            visible_if: None,
            color_formula: Some("IF([amout] < 0, \"#c00\", \"\")".into()),
            background_formula: Some("IF(".into()),
            can_grow: false,
            flow: None,
            bold_if: None,
        };
        r.detail = Band { height_mm: 5.0, elements: vec![el.clone()], ..Band::default() };
        assert!(r.validate().unwrap_err().to_string().contains("background_formula"));
        r.detail.elements = vec![Element { background_formula: None, ..el.clone() }];
        let columns = [Column { name: "amount".into(), field_type: FieldType::Number }];
        assert!(r.check(Some(&columns)).iter().any(|d| d.location == "detail.elements[0].color_formula" && d.message.contains("amout")));
        // Bold is decided the same way.
        let bold = Element { color_formula: None, background_formula: None, bold_if: Some("[amount] >".into()), ..el };
        r.detail.elements = vec![bold.clone()];
        assert!(r.validate().unwrap_err().to_string().contains("bold_if"));
        r.detail.elements = vec![Element { bold_if: Some("[amout] > 0".into()), ..bold }];
        assert!(r.check(Some(&columns)).iter().any(|d| d.location == "detail.elements[0].bold_if" && d.message.contains("amout")));
        let json = serde_json::to_string(&r.detail.elements[0]).unwrap();
        assert!(json.contains("\"bold_if\":\"[amout] > 0\""), "{json}");
    }

    #[test]
    fn page_numbers_in_named_formulas_are_flagged() {
        let mut r = Report::new("t");
        r.formulas = vec![FormulaField { name: "page".into(), expression: "PAGENUMBER() & \"/\" & TOTALPAGES()".into() }];
        let found = r.check(None);
        assert!(found.iter().any(|d| d.location == "formulas[0]" && d.message.contains("#N/A")), "{found:?}");
    }

    #[test]
    fn bands_are_found_by_the_names_diagnostics_use() {
        let mut r = Report::new("t");
        r.groups.push(Group {
            field: "g".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band::default(),
            footer: Band::default(),
            restart_page_numbers: false,
            min_rows: None,
        });
        for (name, _) in Report::bands(&r.clone()) {
            assert!(r.band_mut(&name).is_some(), "{name}");
        }
        if let Some(b) = r.band_mut("groups[0].footer") {
            b.height_mm = 7.0;
        }
        assert_eq!(r.groups.first().map(|g| g.footer.height_mm), Some(7.0));
        for bad in ["groups[1].header", "groups[0].middle", "groups[x].header", "nope", ""] {
            assert!(r.band_mut(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn barcodes_need_one_encodable_value() {
        let read: Content = serde_json::from_str(r#"{"kind":"barcode","symbology":"qr","field":"url"}"#).unwrap();
        assert_eq!(
            read,
            Content::Barcode { symbology: Symbology::Qr, field: Some("url".into()), text: None, show_text: true, ec_level: EcLevel::M, check: false }
        );
        let with = |content: Content| {
            let mut r = Report::new("x");
            r.detail = Band {
                height_mm: 20.0,
                elements: vec![Element {
                    x_mm: 0.0,
                    y_mm: 0.0,
                    width_mm: 60.0,
                    height_mm: 15.0,
                    style: TextStyle::default(),
                    content,
                    format: None,
                    visible_if: None,
                    background_formula: None,
                    color_formula: None,
                    can_grow: false,
                    flow: None,
                    bold_if: None,
                }],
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
            r
        };
        let fixed = |text: &str| Content::Barcode {
            symbology: Symbology::Ean13,
            field: None,
            text: Some(text.into()),
            show_text: true,
            ec_level: EcLevel::M,
            check: false,
        };
        assert!(with(fixed("400638133393")).validate().is_ok());
        // A fixed text is known before rendering: an EAN-13 in 60 mm is wide enough, a long
        // Code 128 there is not.
        let narrow = |r: &Report| r.check(None).into_iter().filter(|d| d.message.contains("modules come out")).collect::<Vec<_>>();
        assert!(narrow(&with(fixed("400638133393"))).is_empty());
        let long = Content::Barcode {
            symbology: Symbology::Code128,
            field: None,
            text: Some("ORDER-2026-000123456-LYON-WAREHOUSE-B".into()),
            show_text: true,
            ec_level: EcLevel::M,
            check: false,
        };
        let found = narrow(&with(long));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].location, "detail.elements[0]");
        assert_eq!(found[0].severity, Severity::Warning);
        assert!(with(fixed("4006381333932")).validate().unwrap_err().to_string().contains("check digit"));
        let neither = Content::Barcode { symbology: Symbology::Qr, field: None, text: None, show_text: true, ec_level: EcLevel::M, check: false };
        assert!(with(neither).validate().is_err());
        let columns = [Column { name: "asset".into(), field_type: FieldType::Text }];
        let unknown = with(read).check(Some(&columns));
        assert!(unknown.iter().any(|d| d.message.contains("unknown field `url`")), "{unknown:?}");
    }

    #[test]
    fn rows_kept_together_are_checked() {
        let mut r = Report::new("t");
        r.groups.push(Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            restart_page_numbers: false,
            min_rows: Some(3),
            header: Band::default(),
            footer: Band::default(),
        });
        assert!(r.validate().is_ok());
        assert!(!r.check(None).iter().any(|d| d.location == "groups[0].min_rows"));
        r.page.columns = 3;
        r.page.column_order = ColumnOrder::Across;
        assert!(r.check(None).iter().any(|d| d.location == "groups[0].min_rows" && d.message.contains("labels across")));
        r.page.column_order = ColumnOrder::Down;
        r.groups[0].min_rows = Some(1);
        assert!(r.check(None).iter().any(|d| d.location == "groups[0].min_rows" && d.message.contains("does nothing")));
        for n in [0, MAX_ROWS_PER_PAGE + 1] {
            r.groups[0].min_rows = Some(n);
            assert!(r.validate().unwrap_err().to_string().contains("rows kept together"), "{n}");
        }
    }

    #[test]
    fn images_are_embedded_pictures_or_a_field() {
        // A JPEG start with a frame header: 3 × 2 pixels.
        let jpeg = [0xff, 0xd8, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x02, 0x00, 0x03, 0x01, 0x01, 0x11, 0x00];
        let coded = reportcraft_core::base64::encode(&jpeg);
        let json = format!(r#"{{"kind":"image","data":"{coded}","fit":"stretch"}}"#);
        let read: Content = serde_json::from_str(&json).unwrap();
        assert_eq!(read, Content::Image { data: Some(ImageData(jpeg.to_vec().into())), field: None, fit: ImageFit::Stretch, anchor: None });
        assert_eq!(serde_json::to_string(&read).unwrap(), json);
        let by_field: Content = serde_json::from_str(r#"{"kind":"image","field":"photo"}"#).unwrap();
        assert_eq!(by_field, Content::Image { data: None, field: Some("photo".into()), fit: ImageFit::Contain, anchor: None });
        assert!(serde_json::from_str::<Content>(r#"{"kind":"image","data":"%%"}"#).is_err());
        let cover = r#"{"kind":"image","field":"photo","fit":"cover","anchor":"end"}"#;
        let read: Content = serde_json::from_str(cover).unwrap();
        assert_eq!(read, Content::Image { data: None, field: Some("photo".into()), fit: ImageFit::Cover, anchor: Some(ImageAnchor::End) });
        assert_eq!(serde_json::to_string(&read).unwrap(), cover);
        assert!(!serde_json::to_string(&by_field).unwrap().contains("anchor"), "centred is left out");
        let with = |content: Content| {
            let mut r = Report::new("x");
            r.detail.height_mm = 20.0;
            r.detail.elements = vec![Element {
                x_mm: 0.0,
                y_mm: 0.0,
                width_mm: 30.0,
                height_mm: 15.0,
                style: TextStyle::default(),
                content,
                format: None,
                visible_if: None,
                background_formula: None,
                color_formula: None,
                can_grow: false,
                flow: None,
                bold_if: None,
            }];
            r
        };
        assert!(with(read).validate().is_ok());
        let not_a_picture = Content::Image { data: Some(ImageData(b"GIF89a".to_vec().into())), field: None, fit: ImageFit::Contain, anchor: None };
        assert!(with(not_a_picture).validate().unwrap_err().to_string().contains("not a PNG, JPEG, WebP or GIF"));
        let neither = Content::Image { data: None, field: None, fit: ImageFit::Contain, anchor: None };
        assert!(with(neither).validate().unwrap_err().to_string().contains("either embedded"));
        let columns = [Column { name: "asset".into(), field_type: FieldType::Text }];
        let unknown = with(by_field.clone()).check(Some(&columns));
        assert!(unknown.iter().any(|d| d.message.contains("unknown field `photo`")), "{unknown:?}");
        let mut in_header = with(by_field);
        in_header.page_header = std::mem::take(&mut in_header.detail);
        let columns = [Column { name: "photo".into(), field_type: FieldType::Text }];
        assert!(in_header.check(Some(&columns)).is_empty(), "a page header's picture comes from its page's first row");
    }

    #[test]
    fn kpi_tiles_read_check_and_validate() {
        let tile: Content = serde_json::from_str(r#"{"kind": "kpi", "value": "amount", "target": 1000}"#).unwrap();
        assert_eq!(
            tile,
            Content::Kpi {
                value: "amount".into(),
                function: AggregateFn::Sum,
                label: None,
                target: Some(Target::Value(1000.0)),
                lower_is_better: false,
                trend: None
            }
        );
        assert!(!serde_json::to_string(&tile).unwrap().contains("lower_is_better"), "left out when false");
        let el = |content: Content| Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 50.0,
            height_mm: 25.0,
            style: TextStyle::default(),
            content,
            format: None,
            visible_if: None,
            color_formula: None,
            background_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        };
        let mut r = Report::new("t");
        r.report_footer = Band { height_mm: 25.0, elements: vec![el(tile)], ..Band::default() };
        assert!(r.validate().is_ok());
        let columns =
            [Column { name: "amount".into(), field_type: FieldType::Number }, Column { name: "branch".into(), field_type: FieldType::Text }];
        assert!(r.check(Some(&columns)).is_empty(), "{:?}", r.check(Some(&columns)));
        // A text field summed shows nothing (counted, it is fine); an unknown field is an error.
        let kpi =
            |value: &str, function| Content::Kpi { value: value.into(), function, label: None, target: None, lower_is_better: false, trend: None };
        r.report_footer.elements = vec![el(kpi("branch", AggregateFn::Sum))];
        assert!(r.check(Some(&columns)).iter().any(|d| d.severity == Severity::Warning && d.message.contains("count it instead")));
        r.report_footer.elements = vec![el(kpi("branch", AggregateFn::Count))];
        assert!(r.check(Some(&columns)).is_empty());
        r.report_footer.elements = vec![el(kpi("amout", AggregateFn::Sum))];
        assert!(r.check(Some(&columns)).iter().any(|d| d.severity == Severity::Error && d.message.contains("amout")));
        // A target that isn't a number, or a caption too long, is refused.
        r.report_footer.elements = vec![el(Content::Kpi {
            value: "amount".into(),
            function: AggregateFn::Sum,
            label: None,
            target: Some(Target::Value(f64::NAN)),
            lower_is_better: false,
            trend: None,
        })];
        assert!(r.validate().unwrap_err().to_string().contains("target"));
        // A target formula: read from a string, checked as a formula of the band.
        let tile = |target: &str| -> Content {
            serde_json::from_str(&format!(r#"{{"kind": "kpi", "value": "amount", "target": {target}}}"#)).unwrap_or_else(|e| panic!("{e}"))
        };
        let goal = tile(r#""SUM([amount]) * 1.1""#);
        assert!(matches!(&goal, Content::Kpi { target: Some(Target::Formula(f)), .. } if f == "SUM([amount]) * 1.1"), "{goal:?}");
        assert!(serde_json::to_string(&goal).unwrap().contains(r#""target":"SUM([amount]) * 1.1""#));
        r.report_footer.elements = vec![el(goal)];
        assert!(r.validate().is_ok() && r.check(Some(&columns)).is_empty(), "{:?}", r.check(Some(&columns)));
        r.report_footer.elements = vec![el(tile(r#""SUM([budget])""#))];
        let unknown = r.check(Some(&columns));
        assert!(
            unknown.len() == 1 && unknown[0].location.ends_with(".target") && unknown[0].message.contains("unknown field `budget`"),
            "{unknown:?}"
        );
        r.report_footer.elements = vec![el(tile(r#""PARAM(\"goal\")""#))];
        assert!(r.check(Some(&columns)).iter().any(|d| d.severity == Severity::Warning && d.message.contains("parameter `goal` is not declared")));
        r.report_footer.elements = vec![el(tile(r#""SUM([amount]""#))];
        assert!(r.validate().unwrap_err().to_string().contains("KPI target"));
        r.report_footer.elements = vec![el(Content::Kpi {
            value: "amount".into(),
            function: AggregateFn::Sum,
            label: Some("x".repeat(MAX_KPI_LABEL + 1)),
            target: None,
            lower_is_better: false,
            trend: None,
        })];
        assert!(r.validate().unwrap_err().to_string().contains("caption"));
    }

    #[test]
    fn a_kpi_trend_is_a_date_field_by_month_unless_told_otherwise() {
        let read = |trend: &str| -> Report {
            let json = format!(
                r#"{{"format_version": 1, "title": "t", "report_footer": {{"height_mm": 30, "elements": [{{"x_mm": 0, "y_mm": 0, "width_mm": 60, "height_mm": 30, "content": {{"kind": "kpi", "value": "amount", "trend": {trend}}}}}]}}}}"#
            );
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}: {json}"))
        };
        let trend_of = |r: &Report| match r.report_footer.elements.first().map(|e| &e.content) {
            Some(Content::Kpi { trend: Some(t), .. }) => t.clone(),
            other => panic!("no trend: {other:?}"),
        };
        assert_eq!(trend_of(&read(r#"{"date": "day"}"#)), Trend { date: "day".into(), period: Period::Month });
        let weekly = read(r#"{"date": "day", "period": "week"}"#);
        assert_eq!(trend_of(&weekly).period, Period::Week);
        assert!(serde_json::to_string(&weekly).unwrap_or_default().contains(r#""trend":{"date":"day","period":"week"}"#));
        // Its field must be in the data, and hold text (dates are written as text).
        let columns = [
            Column { name: "day".into(), field_type: FieldType::Text },
            Column { name: "days".into(), field_type: FieldType::Integer },
            Column { name: "amount".into(), field_type: FieldType::Number },
        ];
        let messages = |r: &Report| r.check(Some(&columns)).into_iter().map(|d| (d.severity, d.location, d.message)).collect::<Vec<_>>();
        assert!(messages(&weekly).is_empty(), "{:?}", messages(&weekly));
        let unknown = messages(&read(r#"{"date": "when"}"#));
        assert!(
            unknown.len() == 1 && unknown[0].0 == Severity::Error && unknown[0].1.ends_with(".trend") && unknown[0].2.contains("`when`"),
            "{unknown:?}"
        );
        let number = messages(&read(r#"{"date": "days"}"#));
        assert!(number.len() == 1 && number[0].0 == Severity::Warning && number[0].2.contains("holds no dates"), "{number:?}");
        assert!(serde_json::from_str::<Trend>(r#"{"date": "day", "period": "fortnight"}"#).is_err());
    }

    #[test]
    fn slicers_read_check_and_validate() {
        let json = r#"{"kind": "slicer", "field": "branch"}"#;
        let content: Content = serde_json::from_str(json).unwrap();
        assert_eq!(content, Content::Slicer { field: "branch".into(), label: None, display: SlicerDisplay::List });
        assert_eq!(serde_json::to_value(&content).unwrap(), serde_json::json!({"kind": "slicer", "field": "branch"}));
        let columns = [Column { name: "branch".into(), field_type: FieldType::Text }];
        let mut r = Report::new("t");
        let el = |content: Content| Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 40.0,
            height_mm: 30.0,
            style: TextStyle::default(),
            content,
            format: None,
            visible_if: None,
            color_formula: None,
            background_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        };
        r.report_header = Band { height_mm: 30.0, ..Band::default() };
        r.page_header = Band { height_mm: 30.0, ..Band::default() };
        r.report_header.elements = vec![el(Content::Slicer { field: "branch".into(), label: None, display: SlicerDisplay::List })];
        assert!(r.check(Some(&columns)).is_empty());
        // In the page header too (it lists all the data, not the rows of the page).
        r.page_header.elements = r.report_header.elements.clone();
        assert!(r.check(Some(&columns)).is_empty());
        r.report_header.elements = vec![el(Content::Slicer { field: "brnch".into(), label: None, display: SlicerDisplay::List })];
        assert!(r.check(Some(&columns)).iter().any(|d| d.severity == Severity::Error && d.message.contains("brnch")));
        r.report_header.elements =
            vec![el(Content::Slicer { field: "branch".into(), label: Some("x".repeat(MAX_KPI_LABEL + 1)), display: SlicerDisplay::List })];
        assert!(r.validate().unwrap_err().to_string().contains("caption"));
        // Shown as a drop-down or a range; a range over yes/no values is a mistake.
        let range: Content = serde_json::from_str(r#"{"kind": "slicer", "field": "paid", "display": "range"}"#).unwrap();
        assert_eq!(range, Content::Slicer { field: "paid".into(), label: None, display: SlicerDisplay::Range });
        assert_eq!(serde_json::to_value(&range).unwrap()["display"], "range");
        assert!(serde_json::from_str::<Content>(r#"{"kind": "slicer", "field": "paid", "display": "tiles"}"#).is_err());
        let columns = [Column { name: "paid".into(), field_type: FieldType::Bool }, Column { name: "day".into(), field_type: FieldType::Text }];
        r.page_header.elements.clear();
        r.report_header.elements = vec![el(range)];
        let found = r.check(Some(&columns));
        assert!(found.len() == 1 && found[0].severity == Severity::Warning && found[0].message.contains("yes/no"), "{found:?}");
        r.report_header.elements = vec![el(Content::Slicer { field: "paid".into(), label: None, display: SlicerDisplay::Dropdown })];
        assert!(r.check(Some(&columns)).is_empty());
        r.report_header.elements = vec![el(Content::Slicer { field: "day".into(), label: None, display: SlicerDisplay::Range })];
        assert!(r.check(Some(&columns)).is_empty());
    }
}

#[cfg(test)]
mod chart_tests {
    use super::{Column, Report, Severity};
    use reportcraft_core::FieldType;

    #[test]
    fn a_chart_series_is_a_field_of_the_data_and_older_charts_read_without_one() {
        let report = |series: &str| -> Report {
            let chart = format!(r#"{{"kind": "chart", "chart": "bar", "category": "branch", "value": "amount"{series}}}"#);
            let json = format!(
                r#"{{"format_version": 1, "title": "t", "report_footer": {{"height_mm": 50, "elements": [{{"x_mm": 0, "y_mm": 0, "width_mm": 90, "height_mm": 40, "content": {chart}}}]}}}}"#
            );
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}: {json}"))
        };
        let columns = [
            Column { name: "branch".into(), field_type: FieldType::Text },
            Column { name: "kind".into(), field_type: FieldType::Text },
            Column { name: "amount".into(), field_type: FieldType::Number },
        ];
        let errors =
            |r: &Report| r.check(Some(&columns)).into_iter().filter(|d| d.severity == Severity::Error).map(|d| d.message).collect::<Vec<_>>();
        assert!(errors(&report("")).is_empty());
        assert!(errors(&report(r#", "series": "kind", "stacked": true"#)).is_empty());
        let wrong = errors(&report(r#", "series": "knd""#));
        assert!(wrong.len() == 1 && wrong[0].contains("unknown field `knd`"), "{wrong:?}");
        // Saved without the switches that are off.
        let saved = serde_json::to_string(&report("")).unwrap_or_default();
        assert!(!saved.contains("series") && !saved.contains("stacked") && !saved.contains("axis") && !saved.contains("more_values"), "{saved}");
        // More values: fields of the data; a series field beside them, or a pie's, is ignored.
        let warnings = |r: &Report| r.check(Some(&columns)).into_iter().map(|d| d.message).collect::<Vec<_>>();
        assert!(warnings(&report(r#", "more_values": ["amount"]"#)).is_empty());
        let wrong = errors(&report(r#", "more_values": ["amont"]"#));
        assert!(wrong.len() == 1 && wrong[0].contains("unknown field `amont`"), "{wrong:?}");
        let both = warnings(&report(r#", "more_values": ["amount"], "series": "kind""#));
        assert!(both.len() == 1 && both[0].contains("`kind` splits nothing"), "{both:?}");
        let pie: Report = serde_json::from_str(
            &serde_json::to_string(&report(r#", "more_values": ["amount"]"#)).unwrap_or_default().replace(r#""chart":"bar""#, r#""chart":"pie""#),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let pie = warnings(&pie);
        assert!(pie.len() == 1 && pie[0].contains("first value only"), "{pie:?}");
    }

    #[test]
    fn a_chart_line_on_the_right_scale_is_a_field_of_the_data_and_a_pie_draws_none() {
        use super::{AggregateFn, ChartValue, Content};
        let report = |kind: &str, line: &str| -> Report {
            let chart = format!(r#"{{"kind": "chart", "chart": "{kind}", "category": "branch", "value": "amount", "line": {line}}}"#);
            let json = format!(
                r#"{{"format_version": 1, "title": "t", "report_footer": {{"height_mm": 50, "elements": [{{"x_mm": 0, "y_mm": 0, "width_mm": 90, "height_mm": 40, "content": {chart}}}]}}}}"#
            );
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}: {json}"))
        };
        let columns = [
            Column { name: "branch".into(), field_type: FieldType::Text },
            Column { name: "days".into(), field_type: FieldType::Integer },
            Column { name: "amount".into(), field_type: FieldType::Number },
        ];
        let messages = |r: &Report| r.check(Some(&columns)).into_iter().map(|d| (d.severity, d.message)).collect::<Vec<_>>();
        // Its field, its own function and format; saved as they were given.
        let r = report("bar", r#"{"value": "days", "function": "count"}"#);
        let Some(Content::Chart { line: Some(line), .. }) = r.report_footer.elements.first().map(|e| &e.content) else { panic!("no line") };
        assert_eq!(**line, ChartValue { value: "days".into(), function: Some(AggregateFn::Count), format: None });
        assert!(messages(&r).is_empty(), "{:?}", messages(&r));
        let saved = serde_json::to_string(&r).unwrap_or_default();
        assert!(saved.contains(r#""line":{"value":"days","function":"count"}"#), "{saved}");
        assert!(!serde_json::to_string(&report("bar", "null")).unwrap_or_default().contains("line"));
        // A field the data doesn't have; a pie, which draws no line.
        let wrong = messages(&report("line", r#"{"value": "dayz"}"#));
        assert!(wrong.len() == 1 && wrong[0].0 == Severity::Error && wrong[0].1.contains("unknown field `dayz`"), "{wrong:?}");
        let pie = messages(&report("pie", r#"{"value": "days"}"#));
        assert!(pie.len() == 1 && pie[0].0 == Severity::Warning && pie[0].1.contains("a pie draws no line"), "{pie:?}");
    }

    #[test]
    fn a_crosstab_s_more_values_are_fields_of_the_data_and_eight_at_most() {
        use super::{AggregateFn, ChartValue, Content, MAX_CROSSTAB_VALUES};
        let report = |more: &str| -> Report {
            let cross = format!(r#"{{"kind": "crosstab", "rows": "branch", "columns": "month", "value": "amount"{more}}}"#);
            let json = format!(
                r#"{{"format_version": 1, "title": "t", "report_footer": {{"height_mm": 50, "elements": [{{"x_mm": 0, "y_mm": 0, "width_mm": 90, "height_mm": 40, "content": {cross}}}]}}}}"#
            );
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}: {json}"))
        };
        let columns = [
            Column { name: "branch".into(), field_type: FieldType::Text },
            Column { name: "month".into(), field_type: FieldType::Text },
            Column { name: "days".into(), field_type: FieldType::Integer },
            Column { name: "amount".into(), field_type: FieldType::Number },
        ];
        let messages = |r: &Report| r.check(Some(&columns)).into_iter().map(|d| (d.severity, d.message)).collect::<Vec<_>>();
        // Each its field, its own function and format; saved as given, none saved when none.
        let r = report(
            r#", "more_values": [{"value": "days", "function": "avg", "format": {"kind": "number", "decimals": 1}}, {"value": "amount", "function": "count"}]"#,
        );
        let Some(Content::Crosstab { more_values, function, .. }) = r.report_footer.elements.first().map(|e| &e.content) else {
            panic!("no cross-tab")
        };
        assert_eq!((more_values.len(), *function), (2, AggregateFn::Sum));
        assert_eq!(more_values.get(1), Some(&ChartValue { value: "amount".into(), function: Some(AggregateFn::Count), format: None }));
        assert!(messages(&r).is_empty(), "{:?}", messages(&r));
        let saved = serde_json::to_string(&r).unwrap_or_default();
        assert!(saved.contains(r#""more_values":[{"value":"days","function":"avg","format":{"kind":"number","#), "{saved}");
        assert!(!serde_json::to_string(&report("")).unwrap_or_default().contains("more_values"));
        // A field the data doesn't have; more values than a cell shows.
        let wrong = messages(&report(r#", "more_values": [{"value": "dayz"}]"#));
        assert!(wrong.len() == 1 && wrong[0].0 == Severity::Error && wrong[0].1.contains("unknown field `dayz`"), "{wrong:?}");
        let many = [r#"{"value": "days"}"#; MAX_CROSSTAB_VALUES].join(", ");
        let crowded = messages(&report(&format!(r#", "more_values": [{many}]"#)));
        assert!(crowded.len() == 1 && crowded[0].0 == Severity::Warning && crowded[0].1.contains("at most 8 values in a cell"), "{crowded:?}");
        let full = [r#"{"value": "days"}"#; MAX_CROSSTAB_VALUES - 1].join(", ");
        assert!(messages(&report(&format!(r#", "more_values": [{full}]"#))).is_empty());
    }

    #[test]
    fn bookmarks_are_saved_with_the_report_named_once_and_checked_against_the_data() {
        use super::{Bookmark, Filter, MAX_BOOKMARKS, Range};
        let filter = |field: &str, values: &[&str], range: Option<Range>| Filter {
            field: field.into(),
            values: values.iter().map(|v| (*v).to_owned()).collect(),
            range,
        };
        let mut r = Report::new("t");
        let spring = Range { from: Some("2026-03-01".into()), to: Some("2026-05-31".into()) };
        r.bookmarks = vec![
            Bookmark { name: "North".into(), filters: vec![filter("region", &["North"], None)] },
            Bookmark { name: "Spring".into(), filters: vec![filter("day", &[], Some(spring))] },
            Bookmark { name: "Everything".into(), filters: Vec::new() },
        ];
        // Saved and read back as given; a report without any saves none.
        let saved = serde_json::to_string(&r).unwrap();
        assert!(saved.contains(r#""bookmarks":[{"name":"North","filters":[{"field":"region","values":["North"]}]}"#), "{saved}");
        assert_eq!(Report::from_json(&saved).map(|b| b.bookmarks).ok(), Some(r.bookmarks.clone()));
        assert!(!serde_json::to_string(&Report::new("t")).unwrap().contains("bookmarks"));
        // Blank or twice the same names (whatever the case), too many, two filters on a field.
        let invalid = |bookmarks: Vec<Bookmark>| Report { bookmarks, ..Report::new("t") }.validate().is_err();
        let named = |n: &str| Bookmark { name: n.into(), filters: Vec::new() };
        assert!(invalid(vec![named("  ")]) && invalid(vec![named("a\nb")]) && invalid(vec![named(&"x".repeat(81))]));
        assert!(invalid(vec![named("North"), named("north ")]));
        assert!(invalid((0..=MAX_BOOKMARKS).map(|i| named(&format!("b{i}"))).collect()));
        assert!(!invalid((0..MAX_BOOKMARKS).map(|i| named(&format!("b{i}"))).collect()));
        assert!(invalid(vec![Bookmark { name: "x".into(), filters: vec![filter("a", &["1"], None), filter("A", &["2"], None)] }]));
        // A filter on a field the data doesn't have is ignored when applied: a warning.
        let columns = [Column { name: "region".into(), field_type: FieldType::Text }, Column { name: "day".into(), field_type: FieldType::Text }];
        let about = |r: &Report| r.check(Some(&columns)).into_iter().filter(|d| d.location.starts_with("bookmarks")).collect::<Vec<_>>();
        assert!(about(&r).is_empty(), "{:?}", about(&r));
        r.bookmarks[0].filters[0].field = "regoin".into();
        let found = about(&r);
        assert!(found.len() == 1 && found[0].severity == Severity::Warning && found[0].message.contains("`regoin`"), "{found:?}");
        assert_eq!(found[0].location, "bookmarks[0]");
    }

    #[test]
    fn a_scatter_totals_a_field_across_and_warns_without_one() {
        use super::{ChartKind, ChartValue, Content};
        let report = |chart: &str| -> Report {
            let json = format!(
                r#"{{"format_version": 1, "title": "t", "report_footer": {{"height_mm": 50, "elements": [{{"x_mm": 0, "y_mm": 0, "width_mm": 90, "height_mm": 40, "content": {{"kind": "chart", "chart": "scatter", "category": "branch", "value": "amount"{chart}}}}}]}}}}"#
            );
            serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}: {json}"))
        };
        let columns = [
            Column { name: "branch".into(), field_type: FieldType::Text },
            Column { name: "days".into(), field_type: FieldType::Integer },
            Column { name: "amount".into(), field_type: FieldType::Number },
        ];
        let messages = |r: &Report| r.check(Some(&columns)).into_iter().map(|d| (d.severity, d.message)).collect::<Vec<_>>();
        // Its value across, saved as given.
        let r = report(r#", "x": {"value": "days", "format": {"kind": "number", "decimals": 1}}"#);
        let Some(Content::Chart { chart, x: Some(x), .. }) = r.report_footer.elements.first().map(|e| &e.content) else { panic!("no x") };
        assert!(*chart == ChartKind::Scatter && x.value == "days" && x.function.is_none() && x.format.is_some(), "{x:?}");
        assert!(messages(&r).is_empty(), "{:?}", messages(&r));
        let saved = serde_json::to_string(&r).unwrap_or_default();
        assert!(saved.contains(r#""chart":"scatter""#) && saved.contains(r#""x":{"value":"days","#), "{saved}");
        let back: Report = serde_json::from_str(&saved).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            matches!(back.report_footer.elements.first().map(|e| &e.content), Some(Content::Chart { x: Some(b), .. }) if **b == ChartValue { value: "days".into(), function: None, format: x.format.clone() })
        );
        // A field the data doesn't have.
        let wrong = messages(&report(r#", "x": {"value": "dayz"}"#));
        assert!(wrong.len() == 1 && wrong[0].0 == Severity::Error && wrong[0].1.contains("unknown field `dayz`"), "{wrong:?}");
        // Without a value across, a scatter draws nothing; with a line or more values, those go unused.
        let bare = messages(&report(""));
        assert!(bare.len() == 1 && bare[0].0 == Severity::Warning && bare[0].1.contains("a scatter needs a value across"), "{bare:?}");
        let more = messages(&report(r#", "x": {"value": "days"}, "more_values": ["days"], "line": {"value": "days"}"#));
        assert!(more.len() == 2 && more.iter().all(|m| m.0 == Severity::Warning), "{more:?}");
        assert!(
            more.iter().any(|m| m.1.contains("a scatter draws no line")) && more.iter().any(|m| m.1.contains("a scatter shows its first value only")),
            "{more:?}"
        );
    }
}
