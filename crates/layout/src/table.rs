//! A report's detail rows as a plain table, for a "data only" spreadsheet: one column per value
//! the detail band shows (fields, formulas, totals, parameters), after the group fields, and one
//! row per detail row in the report's order, without the report's other bands.

use reportcraft_core::{Cancel, Error, Result, RowSet, Value};
use reportcraft_model::{Band, Content, Element, Format, Report};
use serde::{Deserialize, Serialize};

use crate::{Cell, Context, Datasets, NoPictureFiles, Params, Scope, Writer, group_end, sorted_rows};

/// The detail rows of a report as a table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataTable {
    pub title: String,
    pub columns: Vec<TableColumn>,
    pub rows: Vec<Vec<TableCell>>,
}

impl DataTable {
    /// The table as CSV text (RFC 4180: a header line, then one line per row, fields quoted when
    /// they hold the separator, a quote or a line break, lines ending in CRLF). Numbers, booleans
    /// and dates are written raw for other tools to read (`1234.5`, `TRUE`, `2026-12-05`), not as
    /// the report formats them; text as the report shows it. Text starting with `=`, `+`, `-`,
    /// `@`, a tab or a carriage return gets a leading `'`, so a spreadsheet opening the file never
    /// runs it as a formula.
    pub fn to_csv(&self, separator: char) -> String {
        let mut out = String::new();
        let line = |out: &mut String, fields: &mut dyn Iterator<Item = String>| {
            for (i, f) in fields.enumerate() {
                if i > 0 {
                    out.push(separator);
                }
                out.push_str(&csv_field(&f, separator));
            }
            out.push_str("\r\n");
        };
        line(&mut out, &mut self.columns.iter().map(|c| defused(&c.label)));
        for row in &self.rows {
            line(&mut out, &mut row.iter().map(raw));
        }
        out
    }
}

/// A cell's value for another tool: typed values raw, text as shown (defused).
fn raw(c: &TableCell) -> String {
    match c.cell.as_ref().map(|c| &c.value) {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Int(i)) => i.to_string(),
        Some(Value::Bool(b)) => (if *b { "TRUE" } else { "FALSE" }).to_owned(),
        // Dates are kept as ISO text, already plain.
        Some(Value::Text(t)) => defused(t),
        Some(Value::Null) => String::new(),
        None => defused(&c.text),
    }
}

/// Text a spreadsheet would read as a formula, made plain text with a leading `'`.
fn defused(text: &str) -> String {
    if text.starts_with(['=', '+', '-', '@', '\t', '\r']) { format!("'{text}") } else { text.to_owned() }
}

/// A CSV field, quoted when it must be.
fn csv_field(text: &str, separator: char) -> String {
    if text.contains([separator, '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_owned() }
}

/// A column: its header and the format its values are written with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableColumn {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<Format>,
}

/// A value as the report writes it, and typed when it is a number, a boolean or a date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableCell {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<Cell>,
}

/// Where a column's values come from.
enum Source<'a> {
    /// A group's field, the same on every row of the group.
    Group(&'a str),
    Element(&'a Element),
}

/// `report`'s detail rows over `rows`: the group fields first (unless the detail band shows them
/// already), then each value element of the detail band from top to bottom and left to right.
/// Rows the detail band hides (`visible_if`) are left out; an element it hides leaves its cell
/// blank. Headers are the text of the page or group header above the column, else the field's
/// name (or the formula).
pub fn detail_table(report: &Report, rows: &RowSet, datasets: &Datasets, params: &Params, cancel: &Cancel) -> Result<DataTable> {
    report.validate()?;
    let computed = crate::results::prepared(report, rows, datasets, params, cancel)?;
    let rows = computed.as_ref().unwrap_or(rows);
    let group_cols = report
        .groups
        .iter()
        .map(|g| rows.column_index(&g.field).ok_or_else(|| Error::NotFound(format!("group field `{}`", g.field))))
        .collect::<Result<Vec<_>>>()?;
    let order = sorted_rows(report, rows, &group_cols)?;
    let sources = sources(report);
    let columns = sources.iter().map(|s| column(report, s)).collect();
    let ctx = Context { datasets, params, cancel, files: &NoPictureFiles, depth: 0, filters: &[], all: None };
    let mut w = Writer::new(report, rows, &ctx);
    w.order.clone_from(&order);
    // A table is one sheet: page 1 of 1.
    w.page_totals = Some(vec![1]);
    let innermost = group_cols.len().checked_sub(1);
    let (mut start, mut end) = (0, 0);
    let mut out = Vec::new();
    for (pos, &row) in order.iter().enumerate() {
        if pos % crate::CANCEL_EVERY == 0 {
            cancel.check("the data table")?;
        }
        if pos >= end {
            start = pos;
            end = innermost.map_or(order.len(), |level| group_end(rows, &order, pos, level, &group_cols));
        }
        let group = order.get(start..end).unwrap_or(&order);
        let scope = Scope { group: Some(group), ..Scope::new(std::slice::from_ref(&row), Some(row)) };
        if !w.band_visible(&report.detail, scope) {
            continue;
        }
        let cells = sources
            .iter()
            .map(|s| {
                let (text, cell) = match s {
                    Source::Group(field) => w.eval(&Content::Field { field: (*field).to_owned() }, None, scope),
                    Source::Element(el) if w.element_visible(el, scope) => w.text_of(el, scope),
                    Source::Element(_) => (String::new(), None),
                };
                TableCell { text, cell }
            })
            .collect();
        out.push(cells);
    }
    Ok(DataTable { title: report.title.clone(), columns, rows: out })
}

/// A detail element that writes a value of the data (not fixed text, a picture or a drawing).
fn is_value(content: &Content) -> bool {
    matches!(content, Content::Field { .. } | Content::Formula { .. } | Content::Aggregate { .. } | Content::Parameter { .. })
}

fn sources(report: &Report) -> Vec<Source<'_>> {
    let mut elements: Vec<&Element> = report.detail.elements.iter().filter(|e| is_value(&e.content)).collect();
    elements.sort_by(|a, b| a.y_mm.total_cmp(&b.y_mm).then(a.x_mm.total_cmp(&b.x_mm)));
    let shown = |field: &str| elements.iter().any(|e| matches!(&e.content, Content::Field { field: f } if f.eq_ignore_ascii_case(field)));
    let groups = report.groups.iter().filter(|g| !shown(&g.field)).map(|g| Source::Group(g.field.as_str()));
    groups.chain(elements.iter().map(|e| Source::Element(e))).collect()
}

fn column(report: &Report, source: &Source<'_>) -> TableColumn {
    match source {
        Source::Group(field) => TableColumn { label: (*field).to_owned(), format: None },
        Source::Element(el) => TableColumn { label: header_above(report, el).unwrap_or_else(|| own_label(&el.content)), format: el.format.clone() },
    }
}

/// What a column is called when no header names it.
fn own_label(content: &Content) -> String {
    match content {
        Content::Field { field } => field.clone(),
        Content::Formula { expression } => expression.clone(),
        Content::Aggregate { function, field } => format!("{function:?}({field})").to_lowercase(),
        Content::Parameter { name } => name.clone(),
        _ => String::new(),
    }
}

/// The fixed text above a detail element that titles it: in the innermost group header that has
/// one, else the page header, else the report header; the text whose span covers the element's
/// centre (or whose centre lies in the element) and is no more than twice as wide as it, the
/// lowest in its band.
fn header_above(report: &Report, el: &Element) -> Option<String> {
    let bands = report.groups.iter().rev().map(|g| &g.header).chain([&report.page_header, &report.report_header]);
    bands.into_iter().find_map(|band| title_in(band, el))
}

fn title_in(band: &Band, el: &Element) -> Option<String> {
    let centre = el.x_mm + el.width_mm / 2.0;
    band.elements
        .iter()
        .filter_map(|t| match &t.content {
            Content::Text { text } if !text.trim().is_empty() => Some((t, text)),
            _ => None,
        })
        .filter(|(t, _)| {
            let inside = (t.x_mm..=t.x_mm + t.width_mm).contains(&centre) || (el.x_mm..=el.x_mm + el.width_mm).contains(&(t.x_mm + t.width_mm / 2.0));
            inside && t.width_mm <= 2.0 * el.width_mm.max(1.0)
        })
        .max_by(|(a, _), (b, _)| a.y_mm.total_cmp(&b.y_mm))
        .map(|(_, text)| text.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reportcraft_core::{Column, FieldType};
    use reportcraft_model::{Group, TextStyle};

    fn el(x: f64, w: f64, content: Content) -> Element {
        Element {
            x_mm: x,
            y_mm: 0.0,
            width_mm: w,
            height_mm: 5.0,
            style: TextStyle::default(),
            content,
            format: None,
            visible_if: None,
            color_formula: None,
            background_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        }
    }

    fn rows() -> RowSet {
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        RowSet {
            columns: vec![col("branch", FieldType::Text), col("item", FieldType::Text), col("amount", FieldType::Number)],
            rows: vec![
                vec![Value::Text("Paris".into()), Value::Text("Tent".into()), Value::Number(40.0)],
                vec![Value::Text("Lyon".into()), Value::Text("Chair".into()), Value::Number(5.0)],
                vec![Value::Text("Paris".into()), Value::Text("Stage".into()), Value::Number(100.0)],
            ],
        }
    }

    fn report() -> Report {
        let mut r = Report::new("Rentals");
        r.page_header = Band {
            height_mm: 6.0,
            elements: vec![
                el(0.0, 100.0, Content::Text { text: "Rentals by branch, all items".into() }),
                el(40.0, 30.0, Content::Text { text: "Amount".into() }),
            ],
            ..Band::default()
        };
        r.groups.push(Group {
            field: "branch".into(),
            header: Band { height_mm: 6.0, elements: vec![el(0.0, 30.0, Content::Field { field: "branch".into() })], ..Band::default() },
            keep_together: false,
            repeat_header: false,
            page_break_before: false,
            footer: Band::default(),
            restart_page_numbers: false,
            min_rows: None,
        });
        r.detail = Band {
            height_mm: 5.0,
            elements: vec![
                el(40.0, 30.0, Content::Field { field: "amount".into() }),
                el(5.0, 30.0, Content::Field { field: "item".into() }),
                el(80.0, 20.0, Content::Formula { expression: "RUNNINGSUM([amount])".into() }),
                el(0.0, 5.0, Content::Text { text: "•".into() }),
            ],
            ..Band::default()
        };
        r
    }

    fn texts(t: &DataTable) -> Vec<Vec<&str>> {
        t.rows.iter().map(|r| r.iter().map(|c| c.text.as_str()).collect()).collect()
    }

    #[test]
    fn detail_rows_become_a_table_in_report_order() {
        let t = detail_table(&report(), &rows(), &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
        let labels: Vec<&str> = t.columns.iter().map(|c| c.label.as_str()).collect();
        // The group field first; a title as wide as the page doesn't name the item column.
        assert_eq!(labels, ["branch", "item", "Amount", "RUNNINGSUM([amount])"]);
        // Grouped by branch; running totals restart with each group.
        assert_eq!(texts(&t), [["Lyon", "Chair", "5", "5"], ["Paris", "Tent", "40", "40"], ["Paris", "Stage", "100", "140"]]);
        assert_eq!(t.rows[0][2].cell.as_ref().map(|c| &c.value), Some(&Value::Number(5.0)), "numbers stay typed");
    }

    #[test]
    fn hidden_rows_are_left_out_and_hidden_elements_blank() {
        let mut r = report();
        r.detail.visible_if = Some("[amount] > 10".into());
        r.detail.elements[1].visible_if = Some("[amount] < 50".into());
        r.detail.elements.push(el(110.0, 20.0, Content::Field { field: "branch".into() }));
        let t = detail_table(&r, &rows(), &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
        let labels: Vec<&str> = t.columns.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["item", "Amount", "RUNNINGSUM([amount])", "branch"], "the group field is shown by the detail already");
        assert_eq!(texts(&t), [["Tent", "40", "40", "Paris"], ["", "100", "140", "Paris"]]);
    }

    #[test]
    fn tables_are_written_as_csv_with_raw_values() {
        let mut r = report();
        r.detail.elements[1].format = Some(Format::Text { case: None, prefix: "=".into(), suffix: String::new() });
        let mut data = rows();
        data.rows[1][1] = Value::Text("Chair, \"folding\"".into());
        data.rows[0][2] = Value::Number(1234.5);
        r.detail.elements[0].format = Some(Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true });
        let t = detail_table(&r, &data, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
        let csv = t.to_csv(',');
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert_eq!(lines[0], "branch,item,Amount,RUNNINGSUM([amount])");
        // Amounts raw (not "1,234.50 €"), text quoted when it holds the separator or a quote,
        // and text that would be a formula made plain.
        assert_eq!(lines[1], "Lyon,\"'=Chair, \"\"folding\"\"\",5,5");
        assert_eq!(lines[2], "Paris,'=Tent,1234.5,1234.5");
        assert_eq!(lines.len(), 5, "a CRLF after the last line");
        assert_eq!(t.to_csv(';').lines().next(), Some("branch;item;Amount;RUNNINGSUM([amount])"));
    }

    #[test]
    fn group_header_titles_come_before_the_page_header() {
        let mut r = report();
        r.groups[0].header.elements.push(el(40.0, 30.0, Content::Text { text: "Price".into() }));
        let t = detail_table(&r, &rows(), &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
        assert_eq!(t.columns[2].label, "Price");
    }
}
