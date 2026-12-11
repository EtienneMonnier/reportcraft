//! Golden rendering tests (R2.13): reference reports, built in code, whose laid-out pages are
//! compared with snapshots in `tests/golden/*.txt`. A snapshot records every page and every item's
//! position, size, style and text, so any change to pagination or geometry shows up as a diff.
//!
//! When a change is intended, regenerate the snapshots and review the diff before committing:
//! `REPORTCRAFT_BLESS=1 cargo test -p reportcraft-engine --test golden`.

use std::fmt::Write as _;
use std::path::PathBuf;

use reportcraft_core::{Column, FieldType, RowSet, Value};
use reportcraft_engine::sample;
use reportcraft_layout::{ChartData, ChartPart, Document, Params, Shape, layout};
use reportcraft_model::{AggregateFn, Align, Band, ChartValue, Content, Element, Flow, Format, Group, Report, SortKey, Target, TextStyle};

/// The snapshot text of a document: one header line per page, one line per item.
fn snapshot(doc: &Document) -> String {
    let mut out = format!("document {:?} {:.2}x{:.2}mm, {} page(s)\n", doc.title, doc.width_mm, doc.height_mm, doc.pages.len());
    for (i, page) in doc.pages.iter().enumerate() {
        let _ = writeln!(out, "page {} ({} items)", i + 1, page.items.len());
        for it in &page.items {
            if let Some(ChartPart::Frame(chart)) = &it.chart {
                let _ = writeln!(out, "  {:>7.2} {:>7.2} {:>6.2}x{:<5.2} {}", it.x_mm, it.y_mm, it.width_mm, it.height_mm, chart_frame(chart));
                continue;
            }
            if let Some(shape) = &it.shape {
                let what = match shape {
                    Shape::Line { thickness_mm, color } => format!("line {thickness_mm:.2}mm {color}"),
                    Shape::Rect { border_mm, border_color, fill } => {
                        format!("rect {border_mm:.2}mm {border_color} fill {}", fill.as_deref().unwrap_or("none"))
                    }
                    // Linear: every module. Matrix: its size and dark-module count (the encoders
                    // have their own tests, checked against a decoder).
                    Shape::Barcode { columns, rows, quiet, modules } if *rows == 1 => format!("barcode {columns} modules quiet {quiet} {modules}"),
                    Shape::Barcode { columns, rows, quiet, modules } => {
                        format!("barcode {columns}x{rows} quiet {quiet}, {} dark", modules.bytes().filter(|&b| b == b'1').count())
                    }
                    Shape::Polygon { points, fill } => {
                        let first = points.first().map_or_else(String::new, |[x, y]| format!(" from {x:.2},{y:.2}"));
                        format!("polygon {} corners{first} fill {fill}", points.len())
                    }
                    Shape::Image { format, width_px, height_px, data } => {
                        format!("image {format:?} {width_px}x{height_px} px, {} bytes", data.0.len())
                    }
                };
                let _ = writeln!(out, "  {:>7.2} {:>7.2} {:>6.2}x{:<5.2} {what}", it.x_mm, it.y_mm, it.width_mm, it.height_mm);
                // What a drop-down or range slicer offers when clicked.
                if let Some(choices) = it.pick.as_ref().and_then(|p| p.choices.as_ref()) {
                    let keys: Vec<String> = choices.values.iter().map(|c| format!("{:?}={:?}", c.key, c.text)).collect();
                    let shown =
                        if keys.len() > 6 { format!("{} … {}", keys[..3].join(", "), keys[keys.len() - 2..].join(", ")) } else { keys.join(", ") };
                    let what = if choices.range { "a range over" } else { "the values" };
                    let _ = writeln!(out, "          offers {what} ({}): {shown}", keys.len());
                }
                continue;
            }
            let align = match it.style.align {
                Align::Left => "L",
                Align::Center => "C",
                Align::Right => "R",
            };
            let _ = writeln!(
                out,
                "  {:>7.2} {:>7.2} {:>6.2}x{:<5.2} {:>4.1}pt{}{} {:?}",
                it.x_mm,
                it.y_mm,
                it.width_mm,
                it.height_mm,
                it.style.size_pt,
                if it.style.bold { "B" } else { " " },
                align,
                it.text
            );
            // Colours only when set, so reports without them keep their snapshots.
            if it.style.color.is_some() || it.style.background.is_some() {
                let c = |c: Option<reportcraft_model::Color>| c.map_or_else(|| "-".to_owned(), |c| c.to_string());
                let _ = writeln!(out, "          colour {} on {}", c(it.style.color), c(it.style.background));
            }
            if let Some(((x, y), _)) = it.turn() {
                let _ = writeln!(out, "          turned {}° about {x:.2},{y:.2}", it.angle.unwrap_or_default());
            }
        }
    }
    out
}

/// A chart's frame: what it is, then each category's totals and colours, one line each.
fn chart_frame(c: &ChartData) -> String {
    let flags = [(c.axis, "axis"), (c.values, "values"), (c.stacked, "stacked"), (c.percent, "percent")]
        .iter()
        .filter(|f| f.0)
        .map(|f| f.1)
        .collect::<Vec<_>>();
    let mut out = format!("chart {:?} of {:?} by {:?}", c.kind, c.value, c.category);
    let series: Vec<String> = c.series.iter().zip(&c.series_colours).map(|(s, colour)| format!("{s:?} {colour}")).collect();
    if let Some(field) = &c.series_field {
        let _ = write!(out, " and {field:?} [{}]", series.join(", "));
    } else if c.series.len() > 1 {
        // Several value fields.
        let _ = write!(out, " values [{}]", series.join(", "));
    }
    let _ = write!(out, " [{}] title {:?}", flags.join(" "), c.title.as_deref().unwrap_or(""));
    if let Some(x) = &c.x {
        let _ = write!(out, " across {:?}", x.value);
    }
    let number = |t: &Option<f64>| t.map_or("-".into(), |t| format!("{t:.2}"));
    for (k, ((name, totals), colours)) in c.categories.iter().zip(&c.totals).zip(&c.colours).enumerate() {
        // A scatter's points: across and up.
        let across = c.x.as_ref().and_then(|x| x.totals.get(k));
        let cells: Vec<String> = totals
            .iter()
            .zip(colours)
            .enumerate()
            .map(|(j, (t, colour))| match across.and_then(|a| a.get(j)) {
                Some(x) => format!("({}, {}) {colour}", number(x), number(t)),
                None => format!("{} {colour}", number(t)),
            })
            .collect();
        let _ = write!(out, "\n                                 {name:?}: {}", cells.join(", "));
    }
    if let Some(line) = &c.line {
        let points: Vec<String> =
            line.totals.iter().zip(&line.colours).map(|(t, colour)| format!("{} {colour}", t.map_or("-".into(), |t| format!("{t:.2}")))).collect();
        let _ = write!(out, "\n                                 line {:?} {}: {}", line.value, line.colour, points.join(", "));
    }
    out
}

fn check(name: &str, report: &Report, rows: &RowSet, params: &Params) {
    check_doc(name, &layout(report, rows, params).unwrap());
}

fn check_doc(name: &str, doc: &Document) {
    let actual = snapshot(doc);
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.txt"));
    if std::env::var_os("REPORTCRAFT_BLESS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected =
        std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("missing snapshot {}; run with REPORTCRAFT_BLESS=1 to create it", path.display()));
    if expected != actual {
        let first = expected.lines().zip(actual.lines()).position(|(a, b)| a != b).unwrap_or(0);
        panic!(
            "{name}: rendering differs from {} at line {}\n  expected: {}\n  actual:   {}\n(run with REPORTCRAFT_BLESS=1 if the change is intended, then review the diff)",
            path.display(),
            first + 1,
            expected.lines().nth(first).unwrap_or("<end>"),
            actual.lines().nth(first).unwrap_or("<end>"),
        );
    }
}

fn el(x: f64, w: f64, content: Content, style: TextStyle) -> Element {
    Element {
        x_mm: x,
        y_mm: 0.5,
        width_mm: w,
        height_mm: 5.0,
        style,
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

fn field(name: &str) -> Content {
    Content::Field { field: name.into() }
}

fn agg(function: AggregateFn, field: &str) -> Content {
    Content::Aggregate { function, field: field.into() }
}

/// Deterministic invented data: `n` rentals over regions, branches and items.
fn rentals(n: usize) -> RowSet {
    let regions = ["North", "South"];
    let branches = ["Annecy", "Grenoble", "Lyon", "Valence"];
    let items = ["Generator", "Mini excavator", "Scaffold tower", "Scissor lift", "Pressure washer"];
    let col = |name: &str, t| Column { name: name.into(), field_type: t };
    RowSet {
        columns: vec![
            col("region", FieldType::Text),
            col("branch", FieldType::Text),
            col("item", FieldType::Text),
            col("days", FieldType::Integer),
            col("amount", FieldType::Number),
        ],
        rows: (0..n)
            .map(|i| {
                let days = (i * 7 % 13 + 1) as i64;
                vec![
                    Value::Text(regions[i % 2].into()),
                    Value::Text(branches[i * 3 % 4].into()),
                    Value::Text(items[i % 5].into()),
                    Value::Int(days),
                    Value::Number(days as f64 * 37.5 + (i % 4) as f64 * 0.25),
                ]
            })
            .collect(),
    }
}

#[test]
fn sample_rentals() {
    let (report, csv) = sample::by_name("rentals").unwrap();
    let rows = reportcraft_data::DataSource::read(&reportcraft_data::CsvSource::new(csv), None).unwrap();
    check("sample_rentals", &report, &rows, &Params::new());
}

#[test]
fn sample_rentals_with_parameter() {
    let (report, csv) = sample::by_name("rentals").unwrap();
    let rows = reportcraft_data::DataSource::read(&reportcraft_data::CsvSource::new(csv), None).unwrap();
    let params = Params::from([("period".to_owned(), "Q4 2026".to_owned())]);
    check("sample_rentals_with_parameter", &report, &rows, &params);
}

/// Two group levels over many rows on a small page: groups cross page breaks, page headers and
/// footers repeat, page numbers count the final total.
#[test]
fn nested_groups_across_pages() {
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let right = TextStyle { align: Align::Right, ..plain };
    let mut r = Report::new("Nested groups");
    r.page.width_mm = 148.0;
    r.page.height_mm = 105.0;
    r.page.margin_mm = 8.0;
    r.sort.push(SortKey { field: "amount".into(), descending: true });
    r.report_header = Band {
        height_mm: 9.0,
        elements: vec![el(0.0, 100.0, Content::Text { text: "Nested groups".into() }, bold)],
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
    r.page_header = Band {
        height_mm: 6.0,
        elements: vec![el(0.0, 60.0, Content::Text { text: "Item".into() }, bold)],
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
    r.groups = vec![
        Group {
            field: "region".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band {
                height_mm: 7.0,
                elements: vec![el(0.0, 80.0, field("region"), bold)],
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
                elements: vec![el(90.0, 40.0, agg(AggregateFn::Sum, "amount"), right)],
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
        },
        Group {
            field: "branch".into(),
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            header: Band {
                height_mm: 6.0,
                elements: vec![el(4.0, 80.0, field("branch"), bold)],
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
                elements: vec![el(4.0, 40.0, agg(AggregateFn::Count, "item"), plain), el(90.0, 40.0, agg(AggregateFn::Avg, "amount"), right)],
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
        },
    ];
    r.detail = Band {
        height_mm: 5.0,
        elements: vec![el(8.0, 60.0, field("item"), plain), el(90.0, 40.0, field("amount"), right)],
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
        elements: vec![el(90.0, 40.0, Content::PageNumber, right)],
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
        height_mm: 7.0,
        elements: vec![
            el(0.0, 40.0, agg(AggregateFn::Min, "days"), plain),
            el(45.0, 40.0, agg(AggregateFn::Max, "days"), plain),
            el(90.0, 40.0, agg(AggregateFn::Sum, "amount"), TextStyle { bold: true, ..right }),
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
    check("nested_groups_across_pages", &r, &rentals(60), &Params::new());
}

/// No rows at all: headers, footers and empty aggregates still render on one page.
#[test]
fn empty_data() {
    let (report, _) = sample::by_name("rentals").unwrap();
    let rows = RowSet { columns: rentals(0).columns, rows: Vec::new() };
    check("empty_data", &report, &rows, &Params::new());
}

/// A detail band exactly as tall as the room left: no blank page, no early break.
#[test]
fn bands_that_exactly_fill_the_page() {
    let mut r = Report::new("Exact fit");
    r.page.height_mm = 100.0;
    r.page.margin_mm = 10.0;
    r.page_footer = Band {
        height_mm: 10.0,
        elements: vec![el(0.0, 40.0, Content::PageNumber, TextStyle::default())],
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
    // 100 - 2 * 10 margin - 10 footer = 70 mm of body: seven 10 mm rows per page.
    r.detail = Band {
        height_mm: 10.0,
        elements: vec![el(0.0, 60.0, field("item"), TextStyle::default())],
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
    check("bands_that_exactly_fill_the_page", &r, &rentals(14), &Params::new());
}

/// Locale-aware formats: French separators, euros after the amount, percentages, dates in the
/// locale's pattern and in an explicit one, and values a format doesn't fit.
#[test]
fn formats_in_french() {
    let plain = TextStyle::default();
    let right = TextStyle { align: Align::Right, ..plain };
    let fmt = |el: Element, f: Format| Element { format: Some(f), ..el };
    let eur = Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true };
    let mut r = Report::new("Formats");
    r.locale = "fr".into();
    r.detail = Band {
        height_mm: 6.0,
        elements: vec![
            fmt(el(0.0, 30.0, field("started"), plain), Format::Date { pattern: None, from: None }),
            fmt(el(32.0, 40.0, field("started"), plain), Format::Date { pattern: Some("%d/%m/%y %H:%M".into()), from: None }),
            fmt(el(75.0, 35.0, field("amount"), right), eur.clone()),
            fmt(el(112.0, 25.0, field("ratio"), right), Format::Percent { decimals: 1 }),
            fmt(el(140.0, 30.0, field("note"), plain), Format::Number { decimals: 2, grouping: true }),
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
    r.report_footer = Band {
        height_mm: 6.0,
        elements: vec![
            fmt(el(75.0, 35.0, agg(AggregateFn::Sum, "amount"), right), eur.clone()),
            fmt(el(112.0, 25.0, agg(AggregateFn::Count, "amount"), right), eur),
            fmt(el(0.0, 70.0, Content::Parameter { name: "period".into() }, plain), Format::Date { pattern: None, from: None }),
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
    let col = |name: &str, t| Column { name: name.into(), field_type: t };
    let rows = RowSet {
        columns: vec![
            col("started", FieldType::Text),
            col("amount", FieldType::Number),
            col("ratio", FieldType::Number),
            col("note", FieldType::Text),
        ],
        rows: vec![
            vec![Value::Text("2026-10-01".into()), Value::Number(1234567.891), Value::Number(0.125), Value::Text("n/a".into())],
            vec![Value::Text("2026-10-03 14:05:00+02".into()), Value::Number(-0.004), Value::Number(1.0), Value::Text("42".into())],
            vec![Value::Null, Value::Null, Value::Null, Value::Null],
        ],
    };
    let params = Params::from([("period".to_owned(), "2026-10-01..2026-10-31".to_owned())]);
    check("formats_in_french", &r, &rows, &params);
}

/// Group pagination: each region starts a page and repeats its header on the pages it continues
/// on; each branch is kept on one page when it fits.
#[test]
fn group_pagination() {
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let mut r = Report::new("Group pagination");
    r.page.width_mm = 148.0;
    r.page.height_mm = 105.0;
    r.page.margin_mm = 8.0;
    r.page_header = Band {
        height_mm: 6.0,
        elements: vec![el(0.0, 60.0, Content::Text { text: "Item".into() }, bold)],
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
    r.groups = vec![
        Group {
            field: "region".into(),
            keep_together: false,
            repeat_header: true,
            page_break_before: true,
            header: Band {
                height_mm: 7.0,
                elements: vec![el(0.0, 80.0, field("region"), bold)],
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
                elements: vec![el(0.0, 80.0, Content::Text { text: "end of region".into() }, plain)],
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
        },
        Group {
            field: "branch".into(),
            keep_together: true,
            repeat_header: false,
            page_break_before: false,
            header: Band {
                height_mm: 6.0,
                elements: vec![el(4.0, 80.0, field("branch"), bold)],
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
                elements: vec![el(4.0, 40.0, agg(AggregateFn::Count, "item"), plain)],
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
        },
    ];
    r.detail = Band {
        height_mm: 5.0,
        elements: vec![el(8.0, 60.0, field("item"), plain)],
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
        elements: vec![el(90.0, 40.0, Content::PageNumber, plain)],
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
    check("group_pagination", &r, &rentals(24), &Params::new());
}

/// A5 landscape, three columns: group and detail bands flow down a column then the next, the
/// repeated group header starts each column, and the report footer sits below the columns.
#[test]
fn landscape_columns() {
    use reportcraft_model::{Orientation, PageSetup, Paper};
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let mut r = Report::new("Columns");
    r.page = PageSetup { margin_mm: 10.0, columns: 3, column_gap_mm: 4.0, ..PageSetup::paper(Paper::A5, Orientation::Landscape) };
    r.report_header = Band {
        height_mm: 8.0,
        elements: vec![el(0.0, 190.0, Content::Text { text: "Items by region".into() }, bold)],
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
    r.page_header = Band {
        height_mm: 6.0,
        elements: vec![el(0.0, 190.0, Content::Text { text: "Rentals".into() }, plain)],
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
    r.groups = vec![Group {
        field: "region".into(),
        keep_together: false,
        repeat_header: true,
        page_break_before: false,
        header: Band {
            height_mm: 6.0,
            elements: vec![el(0.0, 56.0, field("region"), bold)],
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
            elements: vec![el(0.0, 56.0, agg(AggregateFn::Count, "item"), plain)],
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
    }];
    r.detail = Band {
        height_mm: 5.0,
        elements: vec![el(2.0, 40.0, field("item"), plain), el(42.0, 14.0, field("days"), plain)],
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
        elements: vec![el(150.0, 40.0, Content::PageNumber, plain)],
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
        elements: vec![el(0.0, 190.0, agg(AggregateFn::Sum, "days"), bold)],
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
    check("landscape_columns", &r, &rentals(70), &Params::new());
}

/// Lines and rectangles: a rule under the page header, a shaded box behind each group header, a
/// framed total, a vertical rule between columns of figures.
#[test]
fn lines_and_boxes() {
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let shape = |x: f64, y: f64, w: f64, h: f64, content: Content| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        style: plain,
        content,
        format: None,
        visible_if: None,
        background_formula: None,
        color_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let line = |color: &str| Content::Line { thickness_mm: 0.3, color: color.into() };
    let mut r = Report::new("Shapes");
    r.page_header = Band {
        height_mm: 8.0,
        elements: vec![el(0.0, 60.0, Content::Text { text: "Item".into() }, bold), shape(0.0, 7.0, 180.0, 0.0, line("#333"))],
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
    r.groups = vec![Group {
        field: "branch".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        header: Band {
            height_mm: 7.0,
            elements: vec![
                shape(0.0, 0.5, 180.0, 6.0, Content::Rect { border_mm: 0.0, border_color: "#000".into(), fill: Some("#eeeeee".into()) }),
                el(2.0, 80.0, field("branch"), bold),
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
        },
        footer: Band {
            height_mm: 8.0,
            elements: vec![
                shape(120.0, 0.5, 60.0, 6.5, Content::Rect { border_mm: 0.4, border_color: "#1f4e79".into(), fill: None }),
                el(122.0, 56.0, agg(AggregateFn::Sum, "amount"), TextStyle { align: Align::Right, ..bold }),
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
        },
        restart_page_numbers: false,
        min_rows: None,
    }];
    r.detail = Band {
        height_mm: 5.0,
        elements: vec![
            el(4.0, 80.0, field("item"), plain),
            shape(118.0, 0.0, 0.0, 5.0, line("#999999")),
            el(122.0, 56.0, field("amount"), TextStyle { align: Align::Right, ..plain }),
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
    check("lines_and_boxes", &r, &rentals(6), &Params::new());
}

/// Labels: three across on A4, 38 mm high, filled left to right then row by row; a region header
/// closes a partly filled row and spans the first column.
#[test]
fn labels_across() {
    use reportcraft_model::{ColumnOrder, PageSetup, Paper};
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let mut r = Report::new("Labels");
    r.page = PageSetup {
        margin_mm: 10.0,
        columns: 3,
        column_gap_mm: 2.5,
        column_order: ColumnOrder::Across,
        ..PageSetup::paper(Paper::A4, reportcraft_model::Orientation::Portrait)
    };
    r.groups = vec![Group {
        field: "region".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        header: Band {
            height_mm: 8.0,
            elements: vec![el(0.0, 60.0, field("region"), bold)],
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
    }];
    r.detail = Band {
        height_mm: 38.0,
        elements: vec![
            el(3.0, 55.0, field("item"), bold),
            Element { y_mm: 8.0, ..el(3.0, 55.0, field("branch"), plain) },
            Element { y_mm: 15.0, ..el(3.0, 55.0, field("days"), plain) },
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
    // 13 North (4 full rows and 1 label) and 12 South labels.
    let mut rows = rentals(25);
    rows.rows.sort_by(|a, b| a[0].sort_cmp(&b[0]));
    check("labels_across", &r, &rows, &Params::new());
}

#[test]
fn barcodes() {
    use reportcraft_model::{EcLevel, Symbology};
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let mut r = Report::new("Asset labels");
    r.page = reportcraft_model::PageSetup { margin_mm: 10.0, columns: 2, column_gap_mm: 5.0, ..reportcraft_model::PageSetup::default() };
    let code = |symbology, field_name: &str, x: f64, y: f64, w: f64, h: f64| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        style: plain,
        format: None,
        content: Content::Barcode { symbology, field: Some(field_name.into()), text: None, show_text: true, ec_level: EcLevel::M, check: false },
        visible_if: None,
        background_formula: None,
        color_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    r.report_header = Band {
        height_mm: 22.0,
        elements: vec![
            el(0.0, 120.0, Content::Text { text: "Asset labels".into() }, bold),
            Element {
                x_mm: 150.0,
                y_mm: 0.0,
                width_mm: 20.0,
                height_mm: 20.0,
                style: plain,
                format: None,
                content: Content::Barcode {
                    symbology: Symbology::Qr,
                    field: None,
                    text: Some("https://example.com/assets".into()),
                    show_text: false,
                    ec_level: EcLevel::Q,
                    check: false,
                },
                visible_if: None,
                background_formula: None,
                color_formula: None,
                can_grow: false,
                flow: None,
                bold_if: None,
            },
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
    r.detail = Band {
        height_mm: 50.0,
        elements: vec![
            el(0.0, 60.0, field("name"), bold),
            code(Symbology::Code128, "asset", 0.0, 7.0, 60.0, 15.0),
            code(Symbology::Ean13, "ean", 0.0, 24.0, 40.0, 20.0),
            code(Symbology::Qr, "url", 62.0, 7.0, 22.0, 22.0),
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
    let col = |name: &str| Column { name: name.into(), field_type: FieldType::Text };
    let text = |v: &str| if v.is_empty() { Value::Null } else { Value::Text(v.into()) };
    let rows = RowSet {
        columns: vec![col("name"), col("asset"), col("ean"), col("url")],
        rows: [
            ["Scaffold tower", "AS-00017", "400638133393", "https://example.com/a/17"],
            ["Mini excavator", "AS-00942", "4006381333931", "https://example.com/a/942"],
            // Not an EAN-13: written as text. No URL: no QR code.
            ["Generator 6 kVA", "AS-01003", "40063813339X", ""],
        ]
        .iter()
        .map(|r| r.iter().map(|v| text(v)).collect())
        .collect(),
    };
    check("barcodes", &r, &rows, &Params::new());
}

#[test]
fn pictures() {
    use reportcraft_core::image::ImageData;
    use reportcraft_layout::pixels::{Rgba, encode_png};
    use reportcraft_model::ImageFit;
    let plain = TextStyle::default();
    // Pictures made here: a 60 × 20 banner, and photos of 30 × 40 and 40 × 30 pixels.
    let picture = |w: u32, h: u32, rgb: [u8; 3]| {
        encode_png(&Rgba { width: w, height: h, pixels: [rgb[0], rgb[1], rgb[2], 255].repeat((w * h) as usize) }).unwrap()
    };
    let image = |x: f64, w: f64, h: f64, data: Option<Vec<u8>>, field: Option<&str>, fit| Element {
        x_mm: x,
        y_mm: 1.0,
        width_mm: w,
        height_mm: h,
        style: plain,
        format: None,
        content: Content::Image { data: data.map(|d| ImageData(d.into())), field: field.map(str::to_owned), fit, anchor: None },
        visible_if: None,
        background_formula: None,
        color_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let mut r = Report::new("Delivery note");
    r.page.height_mm = 120.0;
    r.page_header = Band {
        height_mm: 24.0,
        elements: vec![
            // Proportions kept: 60 × 20 in a 40 × 20 box comes out 40 × 13.33, centred vertically.
            image(0.0, 40.0, 20.0, Some(picture(60, 20, [0x1f, 0x4e, 0x79])), None, ImageFit::Contain),
            el(60.0, 100.0, Content::Text { text: "Delivery note".into() }, TextStyle { bold: true, size_pt: 14.0, ..plain }),
        ],
        ..Band::default()
    };
    r.detail = Band {
        height_mm: 32.0,
        elements: vec![
            image(0.0, 30.0, 30.0, None, Some("photo"), ImageFit::Contain),
            image(35.0, 30.0, 30.0, None, Some("photo"), ImageFit::Stretch),
            el(70.0, 80.0, field("item"), plain),
        ],
        ..Band::default()
    };
    let col = |name: &str| Column { name: name.into(), field_type: FieldType::Text };
    let uri = |bytes: Vec<u8>| Value::Text(reportcraft_core::image::Picture::read(&bytes).unwrap().data_uri());
    let rows = RowSet {
        columns: vec![col("item"), col("photo")],
        rows: vec![
            vec![Value::Text("Scaffold tower".into()), uri(picture(30, 40, [200, 120, 40]))],
            vec![Value::Text("Mini excavator".into()), Value::Text(reportcraft_core::base64::encode(&picture(40, 30, [240, 200, 0])))],
            // No photo, or a value that isn't one: nothing drawn, the text still is.
            vec![Value::Text("Generator 6 kVA".into()), Value::Null],
            vec![Value::Text("Pallet truck".into()), Value::Text("photo to come".into())],
        ],
    };
    check("pictures", &r, &rows, &Params::new());
}

#[test]
fn subreports() {
    use reportcraft_model::{PageSetup, SubreportLink};
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let right = TextStyle { align: Align::Right, ..plain };
    let money = Some(Format::Number { decimals: 2, grouping: true });
    let at = |x: f64, w: f64, content: Content, style: TextStyle| Element { y_mm: 0.0, ..el(x, w, content, style) };

    // The rentals of one customer: titles, one line per rental, a total.
    let mut lines = Report::new("Rentals");
    lines.sort = vec![SortKey { field: "item".into(), descending: false }];
    lines.report_header = Band {
        height_mm: 5.0,
        elements: vec![
            at(0.0, 80.0, Content::Text { text: "Item".into() }, bold),
            at(80.0, 20.0, Content::Text { text: "Days".into() }, bold),
            at(100.0, 40.0, Content::Text { text: "Amount".into() }, TextStyle { align: Align::Right, ..bold }),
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
    lines.detail = Band {
        height_mm: 5.0,
        elements: vec![
            at(0.0, 80.0, field("item"), plain),
            at(80.0, 20.0, field("days"), plain),
            Element { format: money.clone(), ..at(100.0, 40.0, field("amount"), right) },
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
    lines.report_footer = Band {
        height_mm: 6.0,
        elements: vec![
            at(0.0, 80.0, Content::Text { text: "Total".into() }, bold),
            Element { format: money.clone(), ..at(100.0, 40.0, agg(AggregateFn::Sum, "amount"), TextStyle { align: Align::Right, ..bold }) },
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

    let mut r = Report::new("Statements");
    r.page = PageSetup { height_mm: 120.0, margin_mm: 10.0, ..PageSetup::default() };
    r.page_header = Band {
        height_mm: 7.0,
        elements: vec![el(0.0, 100.0, Content::Text { text: "Customer statements".into() }, bold)],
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
        elements: vec![el(150.0, 40.0, Content::PageNumber, right)],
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
        height_mm: 14.0,
        elements: vec![
            el(0.0, 120.0, field("name"), bold),
            Element {
                x_mm: 5.0,
                y_mm: 6.0,
                width_mm: 140.0,
                height_mm: 6.0,
                style: plain,
                format: None,
                content: Content::Subreport {
                    report: Box::new(lines),
                    dataset: "rentals".into(),
                    links: vec![SubreportLink { parent: "id".into(), child: "customer".into() }],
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
            },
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
    r.report_footer = Band {
        height_mm: 6.0,
        elements: vec![el(0.0, 100.0, Content::Text { text: "End of statements".into() }, plain)],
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

    let col = |name: &str, t| Column { name: name.into(), field_type: t };
    let customers = RowSet {
        columns: vec![col("id", FieldType::Integer), col("name", FieldType::Text)],
        rows: [(1, "Alpine BTP"), (2, "Chantiers du Lac"), (3, "Rhône Démolition"), (4, "Savoie Toitures")]
            .iter()
            .map(|(id, name)| vec![Value::Int(*id), Value::Text((*name).into())])
            .collect(),
    };
    // Customer ids as text on this side: links match `1` and `"1"`. Customer 3 rented nothing.
    let items = ["Generator", "Mini excavator", "Scaffold tower", "Scissor lift", "Pressure washer"];
    let mut rentals = vec![];
    for (customer, n) in [(1, 3), (2, 2), (4, 22)] {
        for k in 0..n {
            let item = items[(k * 3 + customer) % items.len()];
            let days = (k * 7 + customer) % 12 + 1;
            rentals.push(vec![
                Value::Text(customer.to_string()),
                Value::Text(format!("{item} #{}", k + 1)),
                Value::Int(days as i64),
                Value::Number(days as f64 * 42.5),
            ]);
        }
    }
    let rentals = RowSet {
        columns: vec![
            col("customer", FieldType::Text),
            col("item", FieldType::Text),
            col("days", FieldType::Integer),
            col("amount", FieldType::Number),
        ],
        rows: rentals,
    };
    let mut datasets = reportcraft_layout::Datasets::new();
    datasets.insert("rentals".into(), std::sync::Arc::new(rentals));
    let doc = reportcraft_layout::render(&r, &customers, &datasets, &Params::new(), &reportcraft_core::Cancel::default()).unwrap();
    check_doc("subreports", &doc);
}

/// Formulas (R2.2): named formulas used as fields, a group on a computed field, and formula
/// elements summarising the group, in a French layout.
#[test]
fn formulas() {
    use reportcraft_model::FormulaField;
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let right = TextStyle { align: Align::Right, ..plain };
    let formula = |e: &str| Content::Formula { expression: e.into() };
    let money = |el: Element| Element { format: Some(Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true }), ..el };
    let mut r = Report::new("Rentals by duration");
    r.locale = "fr".into();
    r.formulas = vec![
        FormulaField { name: "daily".into(), expression: "ROUND([amount] / [days], 2)".into() },
        FormulaField { name: "length".into(), expression: "IFS([days] <= 3, \"1. Short\", [days] <= 8, \"2. Medium\", TRUE, \"3. Long\")".into() },
        FormulaField { name: "label".into(), expression: "UPPER(LEFT([branch], 3)) & \"-\" & [item]".into() },
    ];
    r.sort.push(SortKey { field: "daily".into(), descending: true });
    r.groups.push(Group {
        field: "length".into(),
        keep_together: false,
        repeat_header: true,
        page_break_before: false,
        header: Band {
            height_mm: 7.0,
            elements: vec![el(0.0, 120.0, formula("MID([length], 4, 20) & \" rentals (\" & COUNT([days]) & \")\""), bold)],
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
            height_mm: 7.0,
            elements: vec![
                el(
                    0.0,
                    80.0,
                    formula("\"Average \" & ROUND(AVERAGE([days]), 1) & \" days, \" & COUNTIF([region], \"North\") & \" in the North\""),
                    plain,
                ),
                money(el(140.0, 40.0, formula("SUM([amount])"), right)),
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
        },
        restart_page_numbers: false,
        min_rows: None,
    });
    r.detail = Band {
        height_mm: 5.5,
        elements: vec![
            el(0.0, 70.0, field("label"), plain),
            el(70.0, 15.0, field("days"), right),
            money(el(85.0, 30.0, field("daily"), right)),
            Element { format: Some(Format::Percent { decimals: 1 }), ..el(115.0, 25.0, formula("[amount] / SUM([amount])"), right) },
            money(el(140.0, 40.0, field("amount"), right)),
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
    // Report footer: a share computed from conditional sums.
    r.report_footer = Band {
        height_mm: 7.0,
        elements: Vec::new(),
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
    r.report_footer.elements = vec![
        el(
            0.0,
            120.0,
            formula("\"Long rentals bring \" & ROUND(SUMIF([length], \"3*\", [amount]) / SUM([amount]) * 100, 1) & \" % of the total\""),
            plain,
        ),
        money(el(140.0, 40.0, formula("SUM([amount])"), right)),
    ];
    check("formulas", &r, &rentals(24), &Params::new());
}

/// Page breaks after bands (R2.10): a title page, a page after each branch but the last, and at
/// most three rows on a page; no blank page at the end.
#[test]
fn page_breaks_after_bands_and_rows_per_page() {
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let right = TextStyle { align: Align::Right, ..plain };
    let text = |t: &str| Content::Text { text: t.into() };
    let mut r = Report::new("Breaks");
    r.report_header = Band {
        height_mm: 10.0,
        elements: vec![el(0.0, 100.0, text("Rentals by branch"), bold)],
        page_break_after_if: Some("TRUE".into()),
        ..Band::default()
    };
    r.page_header = Band { height_mm: 7.0, elements: vec![el(0.0, 60.0, text("Rentals"), plain)], ..Band::default() };
    r.groups.push(Group {
        field: "branch".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        header: Band { height_mm: 7.0, elements: vec![el(0.0, 60.0, field("branch"), bold)], ..Band::default() },
        footer: Band {
            height_mm: 7.0,
            elements: vec![el(120.0, 40.0, agg(AggregateFn::Sum, "amount"), right)],
            page_break_after_if: Some("[branch] <> \"Valence\"".into()),
            ..Band::default()
        },
        restart_page_numbers: false,
        min_rows: None,
    });
    r.detail = Band {
        height_mm: 6.0,
        elements: vec![el(0.0, 60.0, field("item"), plain), el(120.0, 40.0, field("amount"), right)],
        rows_per_page: Some(3),
        ..Band::default()
    };
    r.report_footer = Band { height_mm: 7.0, elements: vec![el(0.0, 60.0, text("End of report"), plain)], ..Band::default() };
    check("page_breaks_after", &r, &rentals(14), &Params::new());
}

/// Widow and orphan control (R2.3): each branch keeps at least three rows together where it
/// starts (with its header) and where it ends (before its footer), across pages of a small sheet.
#[test]
fn rows_kept_together() {
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let right = TextStyle { align: Align::Right, ..plain };
    let mut r = Report::new("Rows kept together");
    r.page.width_mm = 148.0;
    r.page.height_mm = 105.0;
    r.page.margin_mm = 8.0;
    r.page_header = Band { height_mm: 6.0, elements: vec![el(0.0, 60.0, Content::Text { text: "Item".into() }, bold)], ..Band::default() };
    r.groups.push(Group {
        field: "branch".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        header: Band { height_mm: 7.0, elements: vec![el(0.0, 60.0, field("branch"), bold)], ..Band::default() },
        footer: Band { height_mm: 7.0, elements: vec![el(100.0, 32.0, agg(AggregateFn::Sum, "amount"), right)], ..Band::default() },
        restart_page_numbers: false,
        min_rows: Some(3),
    });
    r.detail =
        Band { height_mm: 6.0, elements: vec![el(0.0, 60.0, field("item"), plain), el(100.0, 32.0, field("amount"), right)], ..Band::default() };
    check("rows_kept_together", &r, &rentals(30), &Params::new());
}

/// Bands hidden when their data is blank (R2.10): a group footer whose only formula is blank for
/// small branches takes no room there, its label included.
#[test]
fn blank_bands_hide() {
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let right = TextStyle { align: Align::Right, ..plain };
    let formula = |e: &str| Content::Formula { expression: e.into() };
    let mut r = Report::new("Blank bands");
    r.groups.push(Group {
        field: "branch".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        restart_page_numbers: false,
        min_rows: None,
        header: Band { height_mm: 7.0, elements: vec![el(0.0, 60.0, field("branch"), bold)], ..Band::default() },
        footer: Band {
            height_mm: 7.0,
            elements: vec![
                el(0.0, 60.0, Content::Text { text: "Large branch".into() }, bold),
                el(100.0, 40.0, formula("IF(SUM([amount]) > 1000, SUM([amount]), \"\")"), right),
            ],
            hide_when_blank: true,
            ..Band::default()
        },
    });
    r.detail =
        Band { height_mm: 6.0, elements: vec![el(0.0, 60.0, field("item"), plain), el(100.0, 40.0, field("amount"), right)], ..Band::default() };
    check("blank_bands", &r, &rentals(12), &Params::new());
}

/// A different first page (R2.9): a title page without the page header and footer, which the
/// next pages have (the page numbers still count the title page).
#[test]
fn title_page_without_page_header_and_footer() {
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, size_pt: 16.0, ..plain };
    let right = TextStyle { align: Align::Right, ..plain };
    let mut r = Report::new("Title page");
    r.report_header = Band {
        height_mm: 20.0,
        elements: vec![el(0.0, 150.0, Content::Text { text: "Rentals 2026".into() }, bold)],
        page_break_after_if: Some("TRUE".into()),
        ..Band::default()
    };
    r.page_header = Band {
        height_mm: 7.0,
        elements: vec![el(0.0, 60.0, Content::Text { text: "Rentals 2026".into() }, plain)],
        hide_on_first_page: true,
        ..Band::default()
    };
    r.page_footer = Band { height_mm: 7.0, elements: vec![el(140.0, 40.0, Content::PageNumber, right)], hide_on_first_page: true, ..Band::default() };
    r.detail = Band {
        height_mm: 6.0,
        elements: vec![el(0.0, 60.0, field("item"), plain), el(120.0, 40.0, field("amount"), right)],
        rows_per_page: Some(4),
        ..Band::default()
    };
    check("title_page", &r, &rentals(6), &Params::new());
}

/// Boxes side by side (an imported grid row): for each row, a box whose elements are all hidden
/// gives its width to the boxes that grow, and the fixed box after them keeps its place; text that
/// can grow wraps at the width its box has for that row.
#[test]
fn boxes_side_by_side() {
    let plain = TextStyle::default();
    let right = TextStyle { align: Align::Right, ..plain };
    let boxed = |x: f64, w: f64, grows: bool| Some(Flow { row: 1, x_mm: x, width_mm: w, grows });
    let cond = |c: &str| Some(c.to_owned());
    let mut r = Report::new("Boxes");
    r.detail = Band {
        height_mm: 6.0,
        elements: vec![
            Element { flow: boxed(0.0, 20.0, true), can_grow: true, ..el(0.0, 20.0, field("item"), plain) },
            Element { flow: boxed(20.0, 45.0, true), visible_if: cond("[branch] <> \"Lyon\""), ..el(20.0, 30.0, field("branch"), plain) },
            Element {
                flow: boxed(20.0, 45.0, true),
                visible_if: cond("[branch] = \"Valence\""),
                ..el(50.0, 15.0, Content::Text { text: "(depot)".into() }, plain)
            },
            Element {
                flow: boxed(65.0, 30.0, true),
                visible_if: cond("[days] >= 10"),
                ..el(65.0, 30.0, Content::Text { text: "two weeks".into() }, plain)
            },
            Element { flow: boxed(105.0, 25.0, false), ..el(105.0, 25.0, field("days"), right) },
            el(140.0, 40.0, field("amount"), right),
        ],
        ..Band::default()
    };
    check("boxes_side_by_side", &r, &rentals(8), &Params::new());
}

/// Conditions (R2.10): rows, elements and footers shown on a formula, a page break on a value.
#[test]
fn conditions() {
    let plain = TextStyle::default();
    let bold = TextStyle { bold: true, ..plain };
    let right = TextStyle { align: Align::Right, ..plain };
    let cond = |c: &str| Some(c.to_owned());
    let mut r = Report::new("Long rentals");
    r.page_header = Band { height_mm: 7.0, elements: vec![el(0.0, 100.0, Content::Text { text: "Long rentals".into() }, bold)], ..Band::default() };
    r.groups.push(Group {
        field: "region".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        header: Band {
            height_mm: 7.0,
            elements: vec![el(0.0, 60.0, field("region"), bold)],
            page_break_before_if: cond("[region] = \"South\""),
            ..Band::default()
        },
        footer: Band {
            height_mm: 7.0,
            elements: vec![
                el(0.0, 60.0, Content::Formula { expression: "COUNT([days]) & \" rentals\"".into() }, plain),
                el(120.0, 40.0, agg(AggregateFn::Sum, "amount"), right),
            ],
            visible_if: cond("COUNT([days]) > 3"),
            ..Band::default()
        },
        restart_page_numbers: false,
        min_rows: None,
    });
    r.sort.push(SortKey { field: "days".into(), descending: true });
    r.detail = Band {
        height_mm: 5.5,
        elements: vec![
            el(0.0, 60.0, field("item"), plain),
            el(60.0, 20.0, field("days"), right),
            Element { visible_if: cond("[days] >= 10"), ..el(85.0, 30.0, Content::Text { text: "two weeks".into() }, bold) },
            el(120.0, 40.0, field("amount"), right),
        ],
        visible_if: cond("[days] > 2"),
        ..Band::default()
    };
    check("conditions", &r, &rentals(24), &Params::new());
}

/// Colours (R2.4): a coloured header on a background, and amounts below 100 in red by formula.
#[test]
fn colours() {
    use reportcraft_model::Color;
    let header = TextStyle { bold: true, color: Some(Color(0xff, 0xff, 0xff)), background: Some(Color(0x33, 0x55, 0x99)), ..TextStyle::default() };
    let right = TextStyle { align: Align::Right, ..TextStyle::default() };
    let mut r = Report::new("Colours");
    r.page_header = Band {
        height_mm: 7.0,
        elements: vec![el(0.0, 60.0, Content::Text { text: "Item".into() }, header), el(60.0, 40.0, Content::Text { text: "Amount".into() }, header)],
        ..Band::default()
    };
    r.detail = Band {
        height_mm: 5.5,
        elements: vec![
            el(0.0, 60.0, field("item"), TextStyle::default()),
            Element {
                color_formula: Some("IF([amount] < 100, \"#c00\", \"\")".into()),
                background_formula: Some("IF([days] >= 10, \"#ffeecc\", \"\")".into()),
                ..el(60.0, 40.0, field("amount"), right)
            },
        ],
        ..Band::default()
    };
    check("colours", &r, &rentals(8), &Params::new());
}

/// Charts (R5.1): bars per branch in each region's footer, a line and a pie over every row.
#[test]
fn charts() {
    use reportcraft_model::ChartKind;
    let chart = |x: f64, w: f64, h: f64, kind, category: &str, title: &str| Element {
        x_mm: x,
        y_mm: 1.0,
        width_mm: w,
        height_mm: h,
        style: TextStyle::default(),
        content: Content::Chart {
            chart: kind,
            category: category.into(),
            value: "amount".into(),
            function: AggregateFn::Sum,
            title: Some(title.into()),
            axis: false,
            hide_values: false,
            series: None,
            stacked: false,
            percent: false,
            more_values: Vec::new(),
            legend: None,
            line: None,
            x: None,
        },
        format: Some(Format::Number { decimals: 0, grouping: true }),
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let mut r = Report::new("Charts");
    r.groups.push(Group {
        field: "region".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        header: Band {
            height_mm: 7.0,
            elements: vec![el(0.0, 60.0, field("region"), TextStyle { bold: true, ..TextStyle::default() })],
            ..Band::default()
        },
        footer: Band { height_mm: 50.0, elements: vec![chart(0.0, 120.0, 46.0, ChartKind::Bar, "branch", "Amount by branch")], ..Band::default() },
        restart_page_numbers: false,
        min_rows: None,
    });
    r.report_footer = Band {
        height_mm: 60.0,
        elements: vec![
            chart(0.0, 85.0, 55.0, ChartKind::Line, "item", "By item"),
            chart(95.0, 85.0, 55.0, ChartKind::Pie, "branch", "Share by branch"),
        ],
        ..Band::default()
    };
    check("charts", &r, &rentals(24), &Params::new());
}

/// Value scales on charts (R5.1): bars in euros with the scale alone (no data labels), a line
/// with both, and bars of a margin that goes below zero (the scale and the baseline under it).
#[test]
fn chart_scales() {
    use reportcraft_model::{ChartKind, FormulaField};
    let chart = |(x, y): (f64, f64), kind, (category, value): (&str, &str), hide_values, format| Element {
        x_mm: x,
        y_mm: y,
        width_mm: 85.0,
        height_mm: 55.0,
        style: TextStyle::default(),
        content: Content::Chart {
            chart: kind,
            category: category.into(),
            value: value.into(),
            function: AggregateFn::Sum,
            title: Some(format!("{value} by {category}")),
            axis: true,
            hide_values,
            series: None,
            stacked: false,
            percent: false,
            more_values: Vec::new(),
            legend: None,
            line: None,
            x: None,
        },
        format: Some(format),
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let euros = Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true };
    let mut r = Report::new("Chart scales");
    r.formulas = vec![FormulaField { name: "margin".into(), expression: "[amount] - 300".into() }];
    r.report_footer = Band {
        height_mm: 120.0,
        elements: vec![
            chart((0.0, 0.0), ChartKind::Bar, ("branch", "amount"), true, euros),
            chart((95.0, 0.0), ChartKind::Line, ("item", "days"), false, Format::Number { decimals: 0, grouping: true }),
            chart((0.0, 60.0), ChartKind::Bar, ("item", "margin"), false, Format::Number { decimals: 1, grouping: true }),
        ],
        ..Band::default()
    };
    check("chart_scales", &r, &rentals(24), &Params::new());
}

/// Several value fields as the series (R5.1): the amount and its cost side by side by branch,
/// the cost and the margin stacked (their sum, the amount, over each stack), and a line each for
/// the amount and the cost by item; a legend of the fields, which picks nothing.
#[test]
fn chart_values() {
    use reportcraft_model::{ChartKind, FormulaField};
    let chart = |(x, y): (f64, f64), kind, (category, values): (&str, &[&str]), (stacked, hide_values): (bool, bool)| Element {
        x_mm: x,
        y_mm: y,
        width_mm: 85.0,
        height_mm: 55.0,
        format: Some(Format::Currency { symbol: "€".into(), decimals: 0, symbol_after: true }),
        ..el(
            0.0,
            0.0,
            Content::Chart {
                chart: kind,
                category: category.into(),
                value: values.first().map(|v| (*v).to_owned()).unwrap_or_default(),
                more_values: values.iter().skip(1).map(|v| (*v).to_owned()).collect(),
                function: AggregateFn::Sum,
                title: Some(format!("{} by {category}", values.join(", "))),
                axis: true,
                hide_values,
                series: None,
                stacked,
                percent: false,
                legend: None,
                line: None,
                x: None,
            },
            TextStyle::default(),
        )
    };
    let mut r = Report::new("Chart values");
    r.formulas = vec![
        FormulaField { name: "cost".into(), expression: "ROUND([amount] * 0.6, 0)".into() },
        FormulaField { name: "margin".into(), expression: "[amount] - [cost]".into() },
    ];
    r.report_footer = Band {
        height_mm: 120.0,
        elements: vec![
            chart((0.0, 0.0), ChartKind::Bar, ("branch", &["amount", "cost"]), (false, true)),
            chart((95.0, 0.0), ChartKind::Bar, ("branch", &["cost", "margin"]), (true, false)),
            chart((0.0, 60.0), ChartKind::Line, ("item", &["amount", "cost"]), (false, true)),
        ],
        ..Band::default()
    };
    check("chart_values", &r, &rentals(24), &Params::new());
}

/// A line on its own scale on the right (R5.1): the average rental in days over the amounts in
/// euros, its scale sharing their gridlines; the rentals counted over stacked bars whose totals
/// are written (its values make way for theirs); the days over lines by region, legend right.
#[test]
fn chart_line() {
    use reportcraft_model::{ChartKind, LegendPosition};
    let euros = Format::Currency { symbol: "€".into(), decimals: 0, symbol_after: true };
    let chart = |(x, y): (f64, f64), kind, series: Option<&str>, line: Box<ChartValue>, (values, legend): (bool, Option<LegendPosition>)| Element {
        x_mm: x,
        y_mm: y,
        width_mm: 85.0,
        height_mm: 60.0,
        format: Some(euros.clone()),
        ..el(
            0.0,
            0.0,
            Content::Chart {
                chart: kind,
                category: "branch".into(),
                value: "amount".into(),
                more_values: Vec::new(),
                function: AggregateFn::Sum,
                title: Some(format!("amount and {}", line.value)),
                axis: true,
                hide_values: !values,
                series: series.map(str::to_owned),
                stacked: series.is_some() && kind == ChartKind::Bar,
                percent: false,
                legend,
                line: Some(line),
                x: None,
            },
            TextStyle::default(),
        )
    };
    let line = |value: &str, function, format| Box::new(ChartValue { value: value.into(), function, format });
    let mut r = Report::new("Chart line");
    r.report_footer = Band {
        height_mm: 130.0,
        elements: vec![
            chart(
                (0.0, 0.0),
                ChartKind::Bar,
                None,
                line("days", Some(AggregateFn::Avg), Some(Format::Number { decimals: 1, grouping: true })),
                (false, None),
            ),
            chart((95.0, 0.0), ChartKind::Bar, Some("region"), line("item", Some(AggregateFn::Count), None), (true, None)),
            chart((0.0, 65.0), ChartKind::Line, Some("region"), line("days", None, None), (false, Some(LegendPosition::Right))),
        ],
        ..Band::default()
    };
    check("chart_line", &r, &rentals(24), &Params::new());
}

/// Scatter charts (R5.1): each item at its days (across) and amount (up), on scales over their
/// own range, its name beside it; each branch by region at its average days and largest amount,
/// a colour per region; the same with neither scales nor names, the legend below.
#[test]
fn chart_scatter() {
    use reportcraft_model::{ChartKind, ChartValue, LegendPosition};
    let euros = Format::Currency { symbol: "€".into(), decimals: 0, symbol_after: true };
    type Across = (AggregateFn, Box<ChartValue>);
    let chart =
        |(x, y): (f64, f64), (category, series): (&str, Option<&str>), (function, across): Across, (axis, legend): (bool, Option<LegendPosition>)| {
            Element {
                x_mm: x,
                y_mm: y,
                width_mm: 85.0,
                height_mm: 60.0,
                format: Some(euros.clone()),
                ..el(
                    0.0,
                    0.0,
                    Content::Chart {
                        chart: ChartKind::Scatter,
                        category: category.into(),
                        value: "amount".into(),
                        more_values: Vec::new(),
                        function,
                        title: Some(format!("amount by {} and days", series.unwrap_or(category))),
                        axis,
                        hide_values: !axis,
                        series: series.map(str::to_owned),
                        stacked: false,
                        percent: false,
                        legend,
                        line: None,
                        x: Some(across),
                    },
                    TextStyle::default(),
                )
            }
        };
    let days = |function, format| Box::new(ChartValue { value: "days".into(), function, format });
    let average = || days(Some(AggregateFn::Avg), Some(Format::Number { decimals: 1, grouping: true }));
    let mut r = Report::new("Chart scatter");
    r.report_footer = Band {
        height_mm: 130.0,
        elements: vec![
            chart((0.0, 0.0), ("item", None), (AggregateFn::Sum, days(None, None)), (true, None)),
            chart((95.0, 0.0), ("branch", Some("region")), (AggregateFn::Max, average()), (true, None)),
            chart((0.0, 65.0), ("branch", Some("region")), (AggregateFn::Max, average()), (false, Some(LegendPosition::Bottom))),
        ],
        ..Band::default()
    };
    check("chart_scatter", &r, &rentals(24), &Params::new());
}

/// Legends placed at will (R5.1): series below the plot, in a column on the right and on the
/// left; a pie's shares below it, on its left, and none (the pie centred).
#[test]
fn chart_legends() {
    use reportcraft_model::{ChartKind, LegendPosition};
    let chart = |(x, y): (f64, f64), kind, series: Option<&str>, legend| Element {
        x_mm: x,
        y_mm: y,
        width_mm: 85.0,
        height_mm: 50.0,
        format: Some(Format::Number { decimals: 0, grouping: true }),
        ..el(
            0.0,
            0.0,
            Content::Chart {
                chart: kind,
                category: "branch".into(),
                value: "days".into(),
                more_values: Vec::new(),
                function: AggregateFn::Sum,
                title: Some(format!("{legend:?}")),
                axis: true,
                hide_values: true,
                series: series.map(str::to_owned),
                stacked: false,
                percent: false,
                legend: Some(legend),
                line: None,
                x: None,
            },
            TextStyle::default(),
        )
    };
    let mut r = Report::new("Chart legends");
    r.report_footer = Band {
        height_mm: 165.0,
        elements: vec![
            chart((0.0, 0.0), ChartKind::Bar, Some("region"), LegendPosition::Bottom),
            chart((95.0, 0.0), ChartKind::Line, Some("item"), LegendPosition::Right),
            chart((0.0, 55.0), ChartKind::Bar, Some("item"), LegendPosition::Left),
            chart((95.0, 55.0), ChartKind::Pie, None, LegendPosition::Bottom),
            chart((0.0, 110.0), ChartKind::Pie, None, LegendPosition::Left),
            chart((95.0, 110.0), ChartKind::Pie, None, LegendPosition::Hidden),
        ],
        ..Band::default()
    };
    check("chart_legends", &r, &rentals(24), &Params::new());
}

/// Long and many category names under bars and lines (R5.1): 31 days, every few written, with a
/// value scale (from the first day) and without (from the first that fits inside the chart);
/// items whose names take two lines, a word too long shortened with "…".
#[test]
fn chart_category_names() {
    use reportcraft_model::ChartKind;
    let chart = |(x, y, w): (f64, f64, f64), kind, category: &str, axis| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: 50.0,
        style: TextStyle::default(),
        content: Content::Chart {
            chart: kind,
            category: category.into(),
            value: "amount".into(),
            function: AggregateFn::Sum,
            title: Some(format!("Amount by {category}")),
            axis,
            hide_values: true,
            series: None,
            stacked: false,
            percent: false,
            more_values: Vec::new(),
            legend: None,
            line: None,
            x: None,
        },
        format: Some(Format::Number { decimals: 0, grouping: true }),
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let items =
        ["Telescopic handler 14 m", "Scissor lift", "Supercalifragilisticexpialidocious crane", "Pressure washer", "Floor sander", "Mini excavator"];
    let col = |name: &str, t| Column { name: name.into(), field_type: t };
    let rows = RowSet {
        columns: vec![col("day", FieldType::Text), col("item", FieldType::Text), col("amount", FieldType::Number)],
        rows: (0..31)
            .map(|i: usize| {
                vec![
                    Value::Text(format!("2026-10-{:02}", i + 1)),
                    Value::Text(items[i % items.len()].into()),
                    Value::Number((i * 37 % 90 + 10) as f64),
                ]
            })
            .collect(),
    };
    let mut r = Report::new("Chart category names");
    r.report_footer = Band {
        height_mm: 110.0,
        elements: vec![
            chart((0.0, 0.0, 85.0), ChartKind::Bar, "day", true),
            chart((95.0, 0.0, 85.0), ChartKind::Bar, "day", false),
            chart((0.0, 55.0, 85.0), ChartKind::Line, "item", true),
        ],
        ..Band::default()
    };
    check("chart_category_names", &r, &rows, &Params::new());
}

/// Charts split into series (R5.1): bars side by side (each item's days in both regions),
/// stacked bars (each branch's amount by item, with a value scale and each stack's total), a
/// line per region, and bars stacked to 100 % (each item's days by region, as shares).
#[test]
fn chart_series() {
    use reportcraft_model::ChartKind;
    let chart = |(x, y): (f64, f64), kind, (category, value, series): (&str, &str, &str), (stacked, percent)| Element {
        x_mm: x,
        y_mm: y,
        width_mm: 85.0,
        height_mm: 55.0,
        style: TextStyle::default(),
        content: Content::Chart {
            chart: kind,
            category: category.into(),
            value: value.into(),
            function: AggregateFn::Sum,
            title: Some(format!("{value} by {category} and {series}")),
            axis: stacked,
            hide_values: false,
            series: Some(series.into()),
            stacked,
            percent,
            more_values: Vec::new(),
            legend: None,
            line: None,
            x: None,
        },
        format: Some(Format::Number { decimals: 0, grouping: true }),
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let mut r = Report::new("Chart series");
    r.report_footer = Band {
        height_mm: 120.0,
        elements: vec![
            chart((0.0, 0.0), ChartKind::Bar, ("item", "days", "region"), (false, false)),
            chart((95.0, 0.0), ChartKind::Bar, ("branch", "amount", "item"), (true, false)),
            chart((0.0, 60.0), ChartKind::Line, ("item", "days", "region"), (false, false)),
            chart((95.0, 60.0), ChartKind::Bar, ("item", "days", "region"), (true, true)),
        ],
        ..Band::default()
    };
    check("chart_series", &r, &rentals(24), &Params::new());
}

/// KPI trends (R5.1), in French: the revenue by month against a target, rentals counted by
/// quarter, the average days by week (lower being better), each period's name beside the
/// caption, the change from the period before and a sparkline; a short tile without sparkline.
#[test]
fn kpi_trend() {
    use reportcraft_model::{Period, Trend};
    let col = |name: &str, t| Column { name: name.into(), field_type: t };
    // A rental every 8 days from January 3rd, 2026, to late November.
    let rows = RowSet {
        columns: vec![col("date", FieldType::Text), col("amount", FieldType::Number), col("days", FieldType::Integer)],
        rows: (0..41_i64)
            .map(|i| {
                let date = chrono::NaiveDate::from_ymd_opt(2026, 1, 3).and_then(|d| d.checked_add_days(chrono::Days::new(i as u64 * 8)));
                let days = i * 5 % 9 + 1;
                vec![
                    Value::Text(date.map(|d| d.to_string()).unwrap_or_default()),
                    Value::Number(days as f64 * 40.0 + (i % 3) as f64 * 15.0),
                    Value::Int(days),
                ]
            })
            .collect(),
    };
    let tile = |(x, y, h): (f64, f64, f64),
                (label, value, function): (&str, &str, AggregateFn),
                (period, target, lower_is_better): (Period, Option<f64>, bool)| Element {
        x_mm: x,
        y_mm: y,
        width_mm: 58.0,
        height_mm: h,
        style: TextStyle::default(),
        content: Content::Kpi {
            value: value.into(),
            function,
            label: Some(label.into()),
            target: target.map(Target::Value),
            lower_is_better,
            trend: Some(Trend { date: "date".into(), period }),
        },
        format: (value == "amount" && function != AggregateFn::Count).then(|| Format::Currency {
            symbol: "€".into(),
            decimals: 0,
            symbol_after: true,
        }),
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let mut r = Report::new("KPI trend");
    r.locale = "fr".into();
    r.report_header = Band {
        height_mm: 56.0,
        elements: vec![
            tile((0.0, 0.0, 34.0), ("Chiffre d'affaires", "amount", AggregateFn::Sum), (Period::Month, Some(600.0), false)),
            tile((61.0, 0.0, 34.0), ("Locations", "amount", AggregateFn::Count), (Period::Quarter, None, false)),
            tile((122.0, 0.0, 34.0), ("Durée moyenne", "days", AggregateFn::Avg), (Period::Week, None, true)),
            tile((0.0, 37.0, 18.0), ("Chiffre d'affaires", "amount", AggregateFn::Sum), (Period::Month, None, false)),
        ],
        ..Band::default()
    };
    check("kpi_trend", &r, &rows, &Params::new());
}

/// KPI targets from formulas (R5.1): over every row, the target a parameter gives (its default)
/// and a formula that gives no number (no target shown); per region, 250 € per rental there.
#[test]
fn kpi_targets() {
    use reportcraft_model::{ParamType, Parameter};
    let tile = |x: f64, label: &str, target: &str| Element {
        x_mm: x,
        y_mm: 1.0,
        width_mm: 60.0,
        height_mm: 24.0,
        style: TextStyle::default(),
        content: Content::Kpi {
            value: "amount".into(),
            function: AggregateFn::Sum,
            label: Some(label.into()),
            target: Some(Target::Formula(target.into())),
            lower_is_better: false,
            trend: None,
        },
        format: Some(Format::Currency { symbol: "€".into(), decimals: 0, symbol_after: true }),
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let mut r = Report::new("KPI targets");
    r.parameters.push(Parameter { kind: ParamType::Number, ..Parameter::text("goal", "Goal", Some("9000".into())) });
    r.report_header = Band {
        height_mm: 27.0,
        elements: vec![tile(0.0, "Revenue", r#"PARAM("goal")"#), tile(65.0, "Revenue, no target yet", r#""to be decided""#)],
        ..Band::default()
    };
    r.groups.push(Group {
        field: "region".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        header: Band::default(),
        footer: Band { height_mm: 27.0, elements: vec![tile(0.0, "Region", "COUNTA([item]) * 250")], ..Band::default() },
        restart_page_numbers: false,
        min_rows: None,
    });
    check("kpi_targets", &r, &rentals(24), &Params::new());
}

/// KPI tiles (R5.1): a row of tiles over every row (one with a target reached, one missed with
/// lower being better, a count, a currency), then one per region in its group footer.
#[test]
fn kpi_tiles() {
    let tile = |x: f64, value: &str, function, label: Option<&str>, target: Option<f64>, lower_is_better, format| Element {
        x_mm: x,
        y_mm: 1.0,
        width_mm: 42.0,
        height_mm: 24.0,
        style: TextStyle::default(),
        content: Content::Kpi {
            value: value.into(),
            function,
            label: label.map(str::to_owned),
            target: target.map(Target::Value),
            lower_is_better,
            trend: None,
        },
        format,
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let euros = Some(Format::Currency { symbol: "€".into(), decimals: 0, symbol_after: true });
    let mut r = Report::new("KPI tiles");
    r.locale = "fr".into();
    r.report_header = Band {
        height_mm: 27.0,
        elements: vec![
            tile(0.0, "amount", AggregateFn::Sum, Some("Chiffre d'affaires"), Some(5000.0), false, euros.clone()),
            tile(46.0, "days", AggregateFn::Avg, Some("Durée moyenne (jours)"), Some(5.0), true, None),
            tile(92.0, "item", AggregateFn::Count, Some("Locations"), None, false, None),
            tile(138.0, "amount", AggregateFn::Max, None, None, false, euros.clone()),
        ],
        ..Band::default()
    };
    r.groups.push(Group {
        field: "region".into(),
        keep_together: false,
        repeat_header: false,
        page_break_before: false,
        header: Band::default(),
        footer: Band {
            height_mm: 27.0,
            elements: vec![tile(0.0, "amount", AggregateFn::Sum, Some("Région"), Some(2500.0), false, euros)],
            ..Band::default()
        },
        restart_page_numbers: false,
        min_rows: None,
    });
    check("kpi_tiles", &r, &rentals(24), &Params::new());
}

/// Cross-tabs (R5.1): amount by branch and item, with totals, over every row.
#[test]
fn crosstab() {
    let mut r = Report::new("Cross-tab");
    r.report_footer = Band {
        height_mm: 60.0,
        elements: vec![Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 180.0,
            height_mm: 55.0,
            style: TextStyle { size_pt: 9.0, ..TextStyle::default() },
            content: Content::Crosstab {
                rows: "branch".into(),
                columns: "item".into(),
                value: "amount".into(),
                function: AggregateFn::Sum,
                totals: true,
                more_values: Vec::new(),
            },
            format: Some(Format::Number { decimals: 0, grouping: true }),
            visible_if: None,
            color_formula: None,
            background_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        }],
        ..Band::default()
    };
    check("crosstab", &r, &rentals(24), &Params::new());
}

/// A cross-tab that grows (R5.1), in German: 75 customers by quarter under a title, on two
/// pages below the page header, the column headings again at the top of the second, the totals
/// line ("Gesamt") after the last customer, and the note below the cross-tab after its end.
#[test]
fn crosstab_grows() {
    let text = |y: f64, t: &str| Element {
        x_mm: 0.0,
        y_mm: y,
        width_mm: 120.0,
        height_mm: 6.0,
        style: TextStyle { size_pt: 11.0, bold: true, ..TextStyle::default() },
        content: Content::Text { text: t.into() },
        format: None,
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let col = |name: &str, t| Column { name: name.into(), field_type: t };
    let rows = RowSet {
        columns: vec![col("customer", FieldType::Text), col("quarter", FieldType::Text), col("amount", FieldType::Number)],
        rows: (0..75_usize)
            .flat_map(|c| {
                ["Q1", "Q2", "Q3"].into_iter().enumerate().filter(move |(q, _)| (c + q) % 4 != 0).map(move |(q, quarter)| {
                    vec![
                        Value::Text(format!("Kunde {:02}", c + 1)),
                        Value::Text(quarter.into()),
                        Value::Number(((c * 7 + q * 13) % 50 * 10 + 100) as f64),
                    ]
                })
            })
            .collect(),
    };
    let mut r = Report::new("Kundenumsätze");
    r.locale = "de".into();
    r.page_header = Band { height_mm: 8.0, elements: vec![text(0.0, "Kundenumsätze")], ..Band::default() };
    r.report_footer = Band {
        height_mm: 70.0,
        elements: vec![
            text(0.0, "Umsatz je Kunde und Quartal"),
            Element {
                x_mm: 0.0,
                y_mm: 8.0,
                width_mm: 120.0,
                height_mm: 50.0,
                style: TextStyle { size_pt: 9.0, ..TextStyle::default() },
                content: Content::Crosstab {
                    rows: "customer".into(),
                    columns: "quarter".into(),
                    value: "amount".into(),
                    function: AggregateFn::Sum,
                    totals: true,
                    more_values: Vec::new(),
                },
                format: Some(Format::Number { decimals: 0, grouping: true }),
                can_grow: true,
                ..text(0.0, "")
            },
            text(60.0, "Ende der Tabelle"),
        ],
        ..Band::default()
    };
    check("crosstab_grows", &r, &rows, &Params::new());
}

/// A cross-tab with three totals in each cell (R5.1), in French: the amount (in euros), the
/// number of rentals and the average days, one under the other, each named in a column after
/// the branches ("montant", "montant (nombre)", "jours (moyenne)"), a light rule between
/// branches; counts as whole numbers, the average with one decimal.
#[test]
fn crosstab_values() {
    let text = |y: f64, t: &str| Element {
        x_mm: 0.0,
        y_mm: y,
        width_mm: 150.0,
        height_mm: 6.0,
        style: TextStyle { size_pt: 11.0, bold: true, ..TextStyle::default() },
        content: Content::Text { text: t.into() },
        format: None,
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let col = |name: &str, t| Column { name: name.into(), field_type: t };
    let branches = ["Annecy", "Grenoble", "Lyon", "Valence"];
    let rows = RowSet {
        columns: vec![
            col("agence", FieldType::Text),
            col("trimestre", FieldType::Text),
            col("jours", FieldType::Integer),
            col("montant", FieldType::Number),
        ],
        rows: (0..24_usize)
            .map(|i| {
                let days = (i * 7 % 13 + 1) as i64;
                vec![
                    Value::Text(branches[i * 3 % 4].into()),
                    Value::Text(["T1", "T2", "T3"][i % 3].into()),
                    Value::Int(days),
                    Value::Number(days as f64 * 37.5 + (i % 4) as f64 * 0.25),
                ]
            })
            .collect(),
    };
    let mut r = Report::new("Locations");
    r.locale = "fr".into();
    r.report_footer = Band {
        height_mm: 90.0,
        elements: vec![
            text(0.0, "Locations par agence et par trimestre"),
            Element {
                y_mm: 8.0,
                height_mm: 80.0,
                style: TextStyle { size_pt: 9.0, ..TextStyle::default() },
                content: Content::Crosstab {
                    rows: "agence".into(),
                    columns: "trimestre".into(),
                    value: "montant".into(),
                    function: AggregateFn::Sum,
                    totals: true,
                    more_values: vec![
                        ChartValue { value: "montant".into(), function: Some(AggregateFn::Count), format: None },
                        ChartValue {
                            value: "jours".into(),
                            function: Some(AggregateFn::Avg),
                            format: Some(Format::Number { decimals: 1, grouping: true }),
                        },
                    ],
                },
                format: Some(Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true }),
                ..text(0.0, "")
            },
        ],
        ..Band::default()
    };
    check("crosstab_values", &r, &rows, &Params::new());
}

/// A dashboard filtered by its viewer (R5.1): a slicer on the branches with Lyon and Valence
/// ticked, a KPI tile and a bar chart over those two branches only.
#[test]
fn filtered_dashboard() {
    let block = |x: f64, y: f64, w: f64, h: f64, content: Content| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        ..el(0.0, 0.0, content, TextStyle::default())
    };
    let mut r = Report::new("Filtered dashboard");
    r.report_header = Band {
        height_mm: 62.0,
        elements: vec![
            block(
                0.0,
                1.0,
                40.0,
                40.0,
                Content::Slicer { field: "branch".into(), label: Some("Branches".into()), display: reportcraft_model::SlicerDisplay::List },
            ),
            block(
                44.0,
                1.0,
                50.0,
                24.0,
                Content::Kpi { value: "amount".into(), function: AggregateFn::Sum, label: None, target: None, lower_is_better: false, trend: None },
            ),
            block(
                98.0,
                1.0,
                82.0,
                60.0,
                Content::Chart {
                    chart: reportcraft_model::ChartKind::Bar,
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
                },
            ),
        ],
        ..Band::default()
    };
    let filters = [reportcraft_layout::Filter { field: "branch".into(), values: vec!["Lyon".into(), "Valence".into()], range: None }];
    let doc = reportcraft_layout::render_view(
        &r,
        &rentals(24),
        &reportcraft_layout::Datasets::new(),
        &Params::new(),
        &reportcraft_core::Cancel::default(),
        &reportcraft_layout::NoPictureFiles,
        &filters,
    )
    .unwrap();
    check_doc("filtered_dashboard", &doc);
}

/// Blank values named (R5.1), in French: a slicer, a stacked chart and a cross-tab over rows
/// whose branch is null, empty or spaces only and whose region is null, filtered on the blank
/// branches; each "(vide)" picks the blank value, listed last in the slicer and the cross-tab.
#[test]
fn blank_values() {
    let block = |x: f64, y: f64, w: f64, h: f64, content: Content| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        ..el(0.0, 0.0, content, TextStyle::default())
    };
    let mut r = Report::new("Blank values");
    r.locale = "fr".into();
    r.report_header = Band {
        height_mm: 92.0,
        elements: vec![
            block(0.0, 1.0, 40.0, 40.0, Content::Slicer { field: "branch".into(), label: None, display: reportcraft_model::SlicerDisplay::List }),
            block(
                44.0,
                1.0,
                90.0,
                55.0,
                Content::Chart {
                    chart: reportcraft_model::ChartKind::Bar,
                    category: "branch".into(),
                    value: "days".into(),
                    function: AggregateFn::Sum,
                    title: None,
                    axis: false,
                    hide_values: false,
                    series: Some("region".into()),
                    stacked: true,
                    percent: false,
                    more_values: Vec::new(),
                    legend: None,
                    line: None,
                    x: None,
                },
            ),
            block(
                0.0,
                60.0,
                134.0,
                30.0,
                Content::Crosstab {
                    rows: "branch".into(),
                    columns: "region".into(),
                    value: "days".into(),
                    function: AggregateFn::Sum,
                    totals: true,
                    more_values: Vec::new(),
                },
            ),
        ],
        ..Band::default()
    };
    let mut rows = rentals(12);
    let (Some(b), Some(g)) = (rows.column_index("branch"), rows.column_index("region")) else { panic!("rentals has branch and region") };
    for (i, blank) in [(1, Value::Null), (4, Value::Text(String::new())), (7, Value::Text("  ".into()))] {
        rows.rows[i][b] = blank;
    }
    rows.rows[7][g] = Value::Null;
    rows.rows[10][g] = Value::Null;
    let filters = [reportcraft_layout::Filter { field: "branch".into(), values: vec![String::new()], range: None }];
    let doc = reportcraft_layout::render_view(
        &r,
        &rows,
        &reportcraft_layout::Datasets::new(),
        &Params::new(),
        &reportcraft_core::Cancel::default(),
        &reportcraft_layout::NoPictureFiles,
        &filters,
    )
    .unwrap();
    check_doc("blank_values", &doc);
}

/// Slicers shown as drop-downs and ranges (R5.1), in French, over rentals filtered on two
/// branches and a range of dates: the values kept ("Annecy, Lyon", "Annecy +1" when narrow), "Tout"
/// without a filter, the range kept over the track of the days, and the amounts' whole span.
#[test]
fn slicer_display() {
    use reportcraft_model::SlicerDisplay;
    let col = |name: &str, t| Column { name: name.into(), field_type: t };
    // A rental every 8 days from January 3rd, 2026, in three branches and one left blank.
    let rows = RowSet {
        columns: vec![
            col("date", FieldType::Text),
            col("branch", FieldType::Text),
            col("days", FieldType::Integer),
            col("amount", FieldType::Number),
        ],
        rows: (0..41_i64)
            .map(|i| {
                let date = chrono::NaiveDate::from_ymd_opt(2026, 1, 3).and_then(|d| d.checked_add_days(chrono::Days::new(i as u64 * 8)));
                let branch = ["Lyon", "Annecy", "Grenoble", ""]
                    .get(i as usize % 4)
                    .map_or(Value::Null, |b| if b.is_empty() { Value::Null } else { Value::Text((*b).into()) });
                let days = i * 5 % 9 + 1;
                vec![
                    Value::Text(date.map(|d| d.to_string()).unwrap_or_default()),
                    branch,
                    Value::Int(days),
                    Value::Number(days as f64 * 40.0 + (i % 3) as f64 * 15.0),
                ]
            })
            .collect(),
    };
    let euros = || Some(Format::Currency { symbol: "€".into(), decimals: 0, symbol_after: true });
    let block = |(x, y, w, h): (f64, f64, f64, f64), content: Content, format: Option<Format>| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        style: TextStyle::default(),
        content,
        format,
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let slicer = |field: &str, label: &str, display| Content::Slicer { field: field.into(), label: Some(label.into()), display };
    let mut r = Report::new("Slicer display");
    r.locale = "fr".into();
    r.report_header = Band {
        height_mm: 40.0,
        elements: vec![
            block((0.0, 0.0, 50.0, 14.0), slicer("branch", "Agence", SlicerDisplay::Dropdown), None),
            block((55.0, 0.0, 24.0, 14.0), slicer("branch", "Agence", SlicerDisplay::Dropdown), None),
            block((84.0, 0.0, 50.0, 14.0), slicer("days", "Jours", SlicerDisplay::Dropdown), None),
            block((0.0, 18.0, 62.0, 20.0), slicer("date", "Période", SlicerDisplay::Range), None),
            block((67.0, 18.0, 62.0, 20.0), slicer("amount", "Montant", SlicerDisplay::Range), euros()),
            block(
                (134.0, 18.0, 40.0, 20.0),
                Content::Kpi {
                    value: "amount".into(),
                    function: AggregateFn::Sum,
                    label: Some("CA".into()),
                    target: None,
                    lower_is_better: false,
                    trend: None,
                },
                euros(),
            ),
        ],
        ..Band::default()
    };
    let filters = [
        reportcraft_layout::Filter { field: "branch".into(), values: vec!["Lyon".into(), "Annecy".into()], range: None },
        reportcraft_layout::Filter {
            field: "date".into(),
            values: Vec::new(),
            range: Some(reportcraft_layout::Range { from: Some("2026-03-01".into()), to: Some("2026-06-30".into()) }),
        },
    ];
    let doc = reportcraft_layout::render_view(
        &r,
        &rows,
        &reportcraft_layout::Datasets::new(),
        &Params::new(),
        &reportcraft_core::Cancel::default(),
        &reportcraft_layout::NoPictureFiles,
        &filters,
    )
    .unwrap();
    check_doc("slicer_display", &doc);
}

/// A dashboard on a page fitted to its content (R5.1): A4 landscape wide, as tall as its title,
/// its tiles and chart, and the page footer right below them.
#[test]
fn fitted_dashboard() {
    let block = |x: f64, y: f64, w: f64, h: f64, content: Content| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        ..el(0.0, 0.0, content, TextStyle::default())
    };
    let kpi = |value: &str, function, label: &str| Content::Kpi {
        value: value.into(),
        function,
        label: Some(label.into()),
        target: None,
        lower_is_better: false,
        trend: None,
    };
    let mut r = Report::new("Fitted dashboard");
    r.page = reportcraft_model::PageSetup {
        fit_to_content: true,
        margin_mm: 10.0,
        ..reportcraft_model::PageSetup::paper(reportcraft_model::Paper::A4, reportcraft_model::Orientation::Landscape)
    };
    r.report_header = Band {
        height_mm: 72.0,
        elements: vec![
            block(0.0, 0.0, 120.0, 8.0, Content::Text { text: "Rentals".into() }),
            block(0.0, 11.0, 60.0, 24.0, kpi("amount", AggregateFn::Sum, "Revenue")),
            block(0.0, 40.0, 60.0, 24.0, kpi("item", AggregateFn::Count, "Rentals")),
            block(
                66.0,
                11.0,
                211.0,
                60.0,
                Content::Chart {
                    chart: reportcraft_model::ChartKind::Bar,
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
                },
            ),
        ],
        ..Band::default()
    };
    if let Some(title) = r.report_header.elements.first_mut() {
        title.style = TextStyle { size_pt: 16.0, bold: true, ..TextStyle::default() };
    }
    r.page_footer = Band { height_mm: 6.0, elements: vec![block(0.0, 1.0, 40.0, 5.0, Content::PageNumber)], ..Band::default() };
    check("fitted_dashboard", &r, &rentals(24), &Params::new());
}

/// A page fitted to its content is as wide as its elements (R5.1): on A4 portrait, two tiles
/// and a page number 125 mm wide give a page of 141 mm with its 8 mm margins.
#[test]
fn fitted_width() {
    let block = |x: f64, y: f64, w: f64, h: f64, content: Content| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        ..el(0.0, 0.0, content, TextStyle::default())
    };
    let kpi = |value: &str, function, label: &str| Content::Kpi {
        value: value.into(),
        function,
        label: Some(label.into()),
        target: None,
        lower_is_better: false,
        trend: None,
    };
    let mut r = Report::new("Fitted width");
    r.page = reportcraft_model::PageSetup { fit_to_content: true, margin_mm: 8.0, ..reportcraft_model::PageSetup::default() };
    r.report_header = Band {
        height_mm: 30.0,
        elements: vec![
            block(0.0, 0.0, 60.0, 26.0, kpi("amount", AggregateFn::Sum, "Revenue")),
            block(65.0, 0.0, 60.0, 26.0, kpi("item", AggregateFn::Count, "Rentals")),
        ],
        ..Band::default()
    };
    let mut number = block(0.0, 1.0, 125.0, 5.0, Content::PageNumber);
    number.style.align = reportcraft_model::Align::Right;
    r.page_footer = Band { height_mm: 6.0, elements: vec![number], ..Band::default() };
    check("fitted_width", &r, &rentals(24), &Params::new());
}
