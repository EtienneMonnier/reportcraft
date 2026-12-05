//! A laid-out report to an XLSX workbook: one sheet, a row per line of the report, a column per
//! left edge, numbers and dates kept as typed cells with their number format.

use std::collections::BTreeMap;

use reportcraft_core::{Cancel, Error, Result, Value};
use reportcraft_layout::{DataTable, Document, Item, TableCell};
use reportcraft_model::{Align, Format};
use rust_xlsxwriter::{DocProperties, Format as XFormat, FormatAlign, Table, TableColumn, Workbook, Worksheet};

use crate::pictures::{Placed, Pngs, placed};
use crate::{Output, SAME_LINE_MM, mm_to_points, page_lines, skipped_warning};

/// Excel's widest column, in pixels (255 characters).
const MAX_COLUMN_PX: f64 = 1_790.0;
/// Excel's tallest row, in points.
const MAX_ROW_PT: f64 = 409.0;
/// Excel's last row and column.
const MAX_ROWS: usize = 1_048_576;
const MAX_COLUMNS: usize = 16_384;

/// Writes `doc` (best laid out continuously: `reportcraft_layout::render_continuous`) as XLSX.
pub fn to_xlsx(doc: &Document, cancel: &Cancel) -> Result<Output> {
    let fail = |e: rust_xlsxwriter::XlsxError| Error::Invalid(format!("XLSX: {e}"));
    let mut workbook = Workbook::new();
    // A fixed creation date: the same report gives the same file.
    let epoch = chrono::NaiveDate::from_ymd_opt(1980, 1, 1).unwrap_or_default();
    workbook.set_properties(&DocProperties::new().set_title(&doc.title).set_creation_datetime(&epoch));
    let sheet = workbook.add_worksheet();
    sheet.set_name(sheet_name(&doc.title)).map_err(fail)?;

    let (rows, skipped) = sheet_rows(doc);
    let columns = column_edges(rows.iter().flat_map(|r| r.items.iter().map(|it| it.x_mm).chain(r.pictures.iter().map(|p| p.x_mm))));
    if rows.len() > MAX_ROWS || columns.len() > MAX_COLUMNS {
        return Err(Error::TooLarge("the report has more rows or columns than a spreadsheet holds".into()));
    }
    // Column widths: up to the next column's edge, the last one as wide as its widest item.
    let right = rows
        .iter()
        .flat_map(|r| r.items.iter().map(|it| it.x_mm + it.width_mm).chain(r.pictures.iter().map(|p| p.x_mm + p.width_mm)))
        .fold(0.0, f64::max);
    let edges: Vec<f64> = columns.keys().map(|k| *k as f64 / 10.0).collect();
    for (c, x) in edges.iter().enumerate() {
        let next = edges.get(c + 1).copied().unwrap_or(right);
        let px = ((next - x) * 96.0 / 25.4).clamp(8.0, MAX_COLUMN_PX);
        sheet.set_column_width_pixels(u16::try_from(c).unwrap_or(u16::MAX), px.round() as u32).map_err(fail)?;
    }
    for (r, line) in rows.iter().enumerate() {
        if r % 1_024 == 0 {
            cancel.check("the XLSX export")?;
        }
        let row = u32::try_from(r).map_err(|_| Error::TooLarge("too many rows".into()))?;
        let text = line.items.iter().map(|it| mm_to_points(it.height_mm).max(it.style.size_pt * 1.3));
        let pictures = line.pictures.iter().map(|p| mm_to_points((p.y_mm - line.top_mm).max(0.0) + p.height_mm));
        let height = text.chain(pictures).fold(0.0, f64::max);
        sheet.set_row_height(row, height.clamp(1.0, MAX_ROW_PT)).map_err(fail)?;
        // Items sharing a column on one line are joined, keeping the first one's style.
        let mut cells: BTreeMap<u16, Vec<&Item>> = BTreeMap::new();
        for it in &line.items {
            let col = columns.get(&key(it.x_mm)).copied().unwrap_or(0);
            cells.entry(col).or_default().push(it);
        }
        // Next to a picture, text is centred in the taller row.
        let middle = !line.pictures.is_empty();
        for (col, items) in cells {
            write_cell(sheet, row, col, &items, middle).map_err(fail)?;
        }
        for p in &line.pictures {
            let col = columns.get(&key(p.x_mm)).copied().unwrap_or(0);
            let image = rust_xlsxwriter::Image::new_from_buffer(&p.png).map_err(fail)?.set_scale_to_size(
                px(p.width_mm).max(1),
                px(p.height_mm).max(1),
                false,
            );
            sheet.insert_image_with_offset(row, col, &image, 0, px((p.y_mm - line.top_mm).max(0.0))).map_err(fail)?;
        }
    }
    let bytes = workbook.save_to_buffer().map_err(fail)?;
    Ok(Output { bytes, warnings: skipped_warning(skipped, "XLSX") })
}

/// Writes a report's detail rows (`reportcraft_layout::detail_table`) as XLSX: one sheet holding
/// an Excel table (a header row with filters, banded rows), values typed with their number
/// format, the header row frozen, each column as wide as its longest value.
pub fn table_to_xlsx(table: &DataTable, cancel: &Cancel) -> Result<Output> {
    let fail = |e: rust_xlsxwriter::XlsxError| Error::Invalid(format!("XLSX: {e}"));
    if table.rows.len() >= MAX_ROWS || table.columns.len() > MAX_COLUMNS {
        return Err(Error::TooLarge("the report has more rows or columns than a spreadsheet holds".into()));
    }
    let mut workbook = Workbook::new();
    let epoch = chrono::NaiveDate::from_ymd_opt(1980, 1, 1).unwrap_or_default();
    workbook.set_properties(&DocProperties::new().set_title(&table.title).set_creation_datetime(&epoch));
    let sheet = workbook.add_worksheet();
    sheet.set_name(sheet_name(&table.title)).map_err(fail)?;
    let headers = unique_headers(table.columns.iter().map(|c| c.label.as_str()));
    let formats: Vec<XFormat> = table
        .columns
        .iter()
        .map(|c| c.format.as_ref().and_then(excel_format).map_or_else(XFormat::new, |code| XFormat::new().set_num_format(code)))
        .collect();
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count() + 3).collect();
    for (r, cells) in table.rows.iter().enumerate() {
        if r % 1_024 == 0 {
            cancel.check("the XLSX export")?;
        }
        let row = u32::try_from(r + 1).map_err(|_| Error::TooLarge("too many rows".into()))?;
        for (c, (cell, format)) in cells.iter().zip(&formats).enumerate() {
            let col = u16::try_from(c).map_err(|_| Error::TooLarge("too many columns".into()))?;
            write_value(sheet, row, col, cell, format).map_err(fail)?;
            if let Some(w) = widths.get_mut(c) {
                *w = (*w).max(cell.text.chars().count() + 1);
            }
        }
    }
    let last_col = u16::try_from(table.columns.len().saturating_sub(1)).unwrap_or(u16::MAX);
    if table.rows.is_empty() {
        // Excel tables need a row under their header: the header alone, in bold.
        let bold = XFormat::new().set_bold();
        for (c, h) in headers.iter().enumerate() {
            sheet.write_string_with_format(0, u16::try_from(c).unwrap_or(u16::MAX), h, &bold).map_err(fail)?;
        }
    } else if !table.columns.is_empty() {
        let columns: Vec<TableColumn> = headers.iter().map(|h| TableColumn::new().set_header(h)).collect();
        let last_row = u32::try_from(table.rows.len()).map_err(|_| Error::TooLarge("too many rows".into()))?;
        sheet.add_table(0, 0, last_row, last_col, &Table::new().set_columns(&columns)).map_err(fail)?;
    }
    for (c, w) in widths.iter().enumerate() {
        // Character widths, as Excel counts them (at most 255).
        sheet.set_column_width(u16::try_from(c).unwrap_or(u16::MAX), (*w).min(80) as f64).map_err(fail)?;
    }
    sheet.set_freeze_panes(1, 0).map_err(fail)?;
    let bytes = workbook.save_to_buffer().map_err(fail)?;
    Ok(Output { bytes, warnings: Vec::new() })
}

/// Column headers Excel accepts in a table: not blank, at most 255 characters, unique whatever
/// their case (a repeated one gets ` 2`, ` 3`…).
fn unique_headers<'a>(labels: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (i, label) in labels.enumerate() {
        let clean: String = label.chars().filter(|c| !c.is_control()).take(240).collect();
        let base = if clean.trim().is_empty() { format!("Column {}", i + 1) } else { clean.trim().to_owned() };
        let mut name = base.clone();
        let mut n = 2;
        while !seen.insert(name.to_lowercase()) {
            name = format!("{base} {n}");
            n += 1;
        }
        out.push(name);
    }
    out
}

/// One value of a data table, typed when the report keeps it typed.
fn write_value(sheet: &mut Worksheet, row: u32, col: u16, cell: &TableCell, format: &XFormat) -> std::result::Result<(), rust_xlsxwriter::XlsxError> {
    let dated = cell.cell.as_ref().and_then(|c| c.format.as_ref()).and_then(excel_format).is_some();
    match cell.cell.as_ref().map(|c| (&c.value, c.format.as_ref())) {
        Some((Value::Int(i), _)) => sheet.write_number_with_format(row, col, *i as f64, format)?,
        Some((Value::Number(n), _)) if n.is_finite() => sheet.write_number_with_format(row, col, *n, format)?,
        // Yes/no: 1 or 0 under a format showing the report's words (the column's may not name them).
        Some((Value::Bool(b), Some(f @ Format::Boolean { .. }))) => match excel_format(f) {
            Some(code) => sheet.write_number_with_format(row, col, f64::from(u8::from(*b)), &format.clone().set_num_format(code))?,
            None => sheet.write_boolean_with_format(row, col, *b, format)?,
        },
        Some((Value::Bool(b), _)) => sheet.write_boolean_with_format(row, col, *b, format)?,
        Some((Value::Text(t), Some(Format::Date { .. }))) if dated => match date(t) {
            Some(dt) => sheet.write_datetime_with_format(row, col, dt, format)?,
            None => sheet.write_string(row, col, &cell.text)?,
        },
        _ if cell.text.is_empty() => sheet,
        _ => sheet.write_string(row, col, &cell.text)?,
    };
    Ok(())
}

/// Pixels at 96 per inch, Excel's unit for picture sizes and offsets.
fn px(mm: f64) -> u32 {
    (mm.max(0.0) * 96.0 / 25.4).round().min(f64::from(u32::MAX)) as u32
}

/// One sheet row: a line of text and the pictures placed on it.
struct Row<'a> {
    top_mm: f64,
    items: Vec<&'a Item>,
    pictures: Vec<Placed>,
}

/// The document's lines of text as rows, page after page, with each picture (images and
/// barcodes) on the first line of its page that starts within its height, or on a row of its
/// own; and how many drawn items are left out (lines, boxes, chart shapes, damaged pictures).
fn sheet_rows(doc: &Document) -> (Vec<Row<'_>>, usize) {
    let mut rows = Vec::new();
    let mut skipped = 0;
    let mut pngs = Pngs::new();
    for page in &doc.pages {
        let (lines, shapes) = page_lines(&page.items);
        let mut page_rows: Vec<Row<'_>> =
            lines.into_iter().map(|items| Row { top_mm: items.first().map_or(0.0, |it| it.y_mm), items, pictures: Vec::new() }).collect();
        let mut drawn = 0;
        for p in page.items.iter().filter_map(|it| placed(it, &mut pngs)) {
            drawn += 1;
            match page_rows.iter_mut().find(|r| r.top_mm >= p.y_mm - SAME_LINE_MM && r.top_mm < p.y_mm + p.height_mm) {
                Some(r) => r.pictures.push(p),
                None => {
                    let at = page_rows.partition_point(|r| r.top_mm <= p.y_mm);
                    page_rows.insert(at, Row { top_mm: p.y_mm, items: Vec::new(), pictures: vec![p] });
                }
            }
        }
        skipped += shapes.saturating_sub(drawn);
        rows.extend(page_rows);
    }
    (rows, skipped)
}

/// A position in tenths of a millimetre, the precision columns are told apart at.
fn key(x_mm: f64) -> i64 {
    (x_mm * 10.0).round() as i64
}

/// Every distinct left edge, in order, with its column number.
fn column_edges(xs: impl Iterator<Item = f64>) -> BTreeMap<i64, u16> {
    let mut edges: BTreeMap<i64, u16> = xs.map(|x| (key(x), 0)).collect();
    for (i, v) in edges.values_mut().enumerate() {
        *v = u16::try_from(i).unwrap_or(u16::MAX);
    }
    edges
}

/// A sheet name Excel accepts: at most 31 characters, none of `[]:*?/\`.
fn sheet_name(title: &str) -> String {
    let name: String = title.chars().filter(|c| !"[]:*?/\\'".contains(*c)).take(31).collect();
    let name = name.trim().to_owned();
    if name.is_empty() { "Report".to_owned() } else { name }
}

fn write_cell(sheet: &mut Worksheet, row: u32, col: u16, items: &[&Item], middle: bool) -> std::result::Result<(), rust_xlsxwriter::XlsxError> {
    let Some(first) = items.first() else { return Ok(()) };
    let mut format = XFormat::new().set_font_size(first.style.size_pt);
    if middle {
        format = format.set_align(FormatAlign::VerticalCenter);
    }
    if first.style.bold {
        format = format.set_bold();
    }
    let rgb = |c: reportcraft_model::Color| rust_xlsxwriter::Color::RGB((u32::from(c.0) << 16) | (u32::from(c.1) << 8) | u32::from(c.2));
    if let Some(c) = first.style.color {
        format = format.set_font_color(rgb(c));
    }
    if let Some(b) = first.style.background {
        format = format.set_background_color(rgb(b));
    }
    format = match first.style.align {
        Align::Left => format,
        Align::Center => format.set_align(FormatAlign::Center),
        Align::Right => format.set_align(FormatAlign::Right),
    };
    if items.len() > 1 {
        let text: Vec<&str> = items.iter().map(|it| it.text.as_str()).filter(|t| !t.is_empty()).collect();
        sheet.write_string_with_format(row, col, text.join(" "), &format)?;
        return Ok(());
    }
    let cell = first.cell.as_ref();
    let num_format = cell.and_then(|c| c.format.as_ref()).and_then(excel_format);
    if let Some(code) = &num_format {
        format = format.set_num_format(code);
    }
    match cell.map(|c| (&c.value, c.format.as_ref())) {
        Some((Value::Int(i), _)) => sheet.write_number_with_format(row, col, *i as f64, &format)?,
        Some((Value::Number(n), _)) if n.is_finite() => sheet.write_number_with_format(row, col, *n, &format)?,
        // Excel shows no number format on TRUE/FALSE: a yes/no is 1 or 0 under one showing the words.
        Some((Value::Bool(b), Some(Format::Boolean { .. }))) if num_format.is_some() => {
            sheet.write_number_with_format(row, col, f64::from(u8::from(*b)), &format)?
        }
        Some((Value::Bool(b), _)) => sheet.write_boolean_with_format(row, col, *b, &format)?,
        Some((Value::Text(t), Some(Format::Date { .. }))) if num_format.is_some() => match date(t) {
            Some(dt) => sheet.write_datetime_with_format(row, col, dt, &format)?,
            None => sheet.write_string_with_format(row, col, &first.text, &format)?,
        },
        _ => sheet.write_string_with_format(row, col, &first.text, &format)?,
    };
    Ok(())
}

/// A date or date-time written as text by a data source (ISO 8601, SQL, RFC 3339).
fn date(text: &str) -> Option<chrono::NaiveDateTime> {
    let t = text.trim();
    if let Ok(d) = chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d") {
        return d.and_hms_opt(0, 0, 0);
    }
    for p in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M"] {
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(t, p) {
            return Some(dt);
        }
    }
    chrono::DateTime::parse_from_rfc3339(t).ok().map(|dt| dt.naive_local())
}

/// An element format as an Excel number format code, which Excel then shows with the reader's
/// own separators. `None` when the format can't be expressed (the cell is then written as text).
pub(crate) fn excel_format(format: &Format) -> Option<String> {
    let decimals = |d: u8| if d == 0 { String::new() } else { format!(".{}", "0".repeat(usize::from(d.min(10)))) };
    Some(match format {
        Format::Number { decimals: d, grouping } => format!("{}{}", if *grouping { "#,##0" } else { "0" }, decimals(*d)),
        Format::Currency { symbol, decimals: d, symbol_after } => {
            let symbol: String = symbol.chars().filter(|c| *c != '"' && *c != '\\').collect();
            if *symbol_after { format!("#,##0{} \"{symbol}\"", decimals(*d)) } else { format!("\"{symbol}\"#,##0{}", decimals(*d)) }
        }
        Format::Percent { decimals: d } => format!("0{}%", decimals(*d)),
        Format::Date { pattern, .. } => excel_date(pattern.as_deref().unwrap_or("%Y-%m-%d"))?,
        // A 1 or 0 shown as the report's words: "Yes";"Yes";"No" (positive; negative; zero).
        Format::Boolean { true_text: Some(yes), false_text: Some(no) } => {
            let literal = |t: &str| t.chars().filter(|c| *c != '"' && *c != '\\' && !c.is_control()).collect::<String>();
            let (yes, no) = (literal(yes), literal(no));
            format!("\"{yes}\";\"{yes}\";\"{no}\"")
        }
        // Written as the words the report shows.
        Format::Boolean { .. } | Format::Text { .. } => return None,
    })
}

/// A `strftime` pattern as an Excel date code (`%d/%m/%Y` → `dd/mm/yyyy`).
fn excel_date(pattern: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            if " /-:.,()".contains(c) {
                out.push(c);
            } else {
                out.push('"');
                out.push(c);
                out.push('"');
            }
            continue;
        }
        let unpadded = chars.peek() == Some(&'-');
        if unpadded {
            chars.next();
        }
        let code = match (chars.next()?, unpadded) {
            ('d', false) => "dd",
            ('d' | 'e', _) => "d",
            ('m', false) => "mm",
            ('m', true) => "m",
            ('Y', _) => "yyyy",
            ('y', _) => "yy",
            ('H' | 'I', false) => "hh",
            ('H' | 'I', true) => "h",
            ('M', _) => "mm",
            ('S', _) => "ss",
            ('B', _) => "mmmm",
            ('b' | 'h', _) => "mmm",
            ('A', _) => "dddd",
            ('a', _) => "ddd",
            ('p', _) => "AM/PM",
            ('F', _) => "yyyy-mm-dd",
            ('T', _) => "hh:mm:ss",
            ('R', _) => "hh:mm",
            ('D', _) => "mm/dd/yy",
            ('%', _) => "\"%\"",
            _ => return None,
        };
        out.push_str(code);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_become_excel_codes() {
        let f = |format: Format| excel_format(&format).unwrap();
        assert_eq!(f(Format::Number { decimals: 2, grouping: true }), "#,##0.00");
        assert_eq!(f(Format::Number { decimals: 0, grouping: false }), "0");
        assert_eq!(f(Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true }), "#,##0.00 \"€\"");
        assert_eq!(f(Format::Currency { symbol: "$\"".into(), decimals: 0, symbol_after: false }), "\"$\"#,##0");
        assert_eq!(f(Format::Percent { decimals: 1 }), "0.0%");
        assert_eq!(f(Format::Date { pattern: Some("%d/%m/%Y %H:%M".into()), from: None }), "dd/mm/yyyy hh:mm");
        assert_eq!(f(Format::Date { pattern: Some("%-d %B %Y".into()), from: None }), "d mmmm yyyy");
        assert_eq!(f(Format::Date { pattern: Some("Le %d".into()), from: None }), "\"L\"\"e\" dd");
        assert_eq!(f(Format::Date { pattern: None, from: None }), "yyyy-mm-dd");
        assert!(excel_format(&Format::Date { pattern: Some("%j".into()), from: None }).is_none(), "day of year: no Excel code");
        assert!(excel_format(&Format::Date { pattern: Some("%".into()), from: None }).is_none());
    }

    #[test]
    fn table_headers_are_unique_and_never_blank() {
        assert_eq!(unique_headers(["Amount", "amount", "", "Amount", " Days "].into_iter()), ["Amount", "amount 2", "Column 3", "Amount 3", "Days"]);
    }

    #[test]
    fn a_data_table_is_written_with_or_without_rows() {
        use reportcraft_layout::{TableCell, TableColumn as Col};
        let column = |label: &str, format| Col { label: label.into(), format };
        let cell = |text: &str, value: Option<Value>| TableCell {
            text: text.into(),
            cell: value.map(|value| reportcraft_layout::Cell { value, format: None }),
        };
        let mut table = DataTable {
            title: "Rentals".into(),
            columns: vec![column("Item", None), column("Amount", Some(Format::Number { decimals: 2, grouping: true }))],
            rows: vec![vec![cell("Tent", None), cell("40.00", Some(Value::Number(40.0)))], vec![cell("", None), cell("", None)]],
        };
        let full = table_to_xlsx(&table, &Cancel::default()).unwrap();
        assert!(full.bytes.starts_with(b"PK"));
        table.rows.clear();
        let empty = table_to_xlsx(&table, &Cancel::default()).unwrap();
        assert!(empty.bytes.starts_with(b"PK"), "no rows: the header alone, no Excel table");
        table.columns.clear();
        assert!(table_to_xlsx(&table, &Cancel::default()).is_ok());
    }

    #[test]
    fn sheet_names_are_what_excel_accepts() {
        assert_eq!(sheet_name("Rentals [Q4] / 2026: all?"), "Rentals Q4  2026 all");
        assert_eq!(sheet_name("  "), "Report");
        assert_eq!(sheet_name(&"x".repeat(40)).len(), 31);
    }
}
