//! A laid-out report to an XLSX workbook: one sheet, a row per line of the report, a column per
//! left edge, numbers and dates kept as typed cells with their number format; charts as native
//! Excel charts over their totals, written on a second sheet.

use std::collections::BTreeMap;

use reportcraft_core::{Cancel, Error, Result, Value};
use reportcraft_layout::{ChartData, ChartPart, DataTable, Document, Item, LineData, TableCell};
use reportcraft_model::{Align, ChartKind, Format, LegendPosition};
use rust_xlsxwriter::{
    Chart, ChartDataLabel, ChartDataLabelPosition, ChartFont, ChartFormat, ChartLegendPosition, ChartLine, ChartMarker, ChartMarkerType, ChartPoint,
    ChartSolidFill, ChartType, DocProperties, Format as XFormat, FormatAlign, Table, TableColumn, Workbook, Worksheet,
};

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
    let mut sheet = Worksheet::new();
    let name = sheet_name(&doc.title);
    sheet.set_name(&name).map_err(fail)?;
    let mut totals = ChartSheet::new(&name, &doc.locale);

    let (rows, skipped) = sheet_rows(doc);
    let columns = column_edges(rows.iter().flat_map(|r| r.items.iter().map(|it| it.x_mm).chain(r.boxes().map(|b| b.0))));
    if rows.len() > MAX_ROWS || columns.len() > MAX_COLUMNS {
        return Err(Error::TooLarge("the report has more rows or columns than a spreadsheet holds".into()));
    }
    // Column widths: up to the next column's edge, the last one as wide as its widest item.
    let right = rows.iter().flat_map(|r| r.items.iter().map(|it| it.x_mm + it.width_mm).chain(r.boxes().map(|b| b.0 + b.2))).fold(0.0, f64::max);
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
        let pictures = line.boxes().map(|(_, y, _, h)| mm_to_points((y - line.top_mm).max(0.0) + h));
        let height = text.chain(pictures).fold(0.0, f64::max);
        sheet.set_row_height(row, height.clamp(1.0, MAX_ROW_PT)).map_err(fail)?;
        // Items sharing a column on one line are joined, keeping the first one's style.
        let mut cells: BTreeMap<u16, Vec<&Item>> = BTreeMap::new();
        for it in &line.items {
            let col = columns.get(&key(it.x_mm)).copied().unwrap_or(0);
            cells.entry(col).or_default().push(it);
        }
        // Next to a picture or a chart, text is centred in the taller row.
        let middle = !line.pictures.is_empty() || !line.charts.is_empty();
        for (col, items) in cells {
            write_cell(&mut sheet, row, col, &items, middle).map_err(fail)?;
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
        for (frame, data) in &line.charts {
            let col = columns.get(&key(frame.x_mm)).copied().unwrap_or(0);
            if let Some(chart) = totals.chart(frame, data)? {
                sheet.insert_chart_with_offset(row, col, &chart, 0, px((frame.y_mm - line.top_mm).max(0.0))).map_err(fail)?;
            }
        }
    }
    workbook.push_worksheet(sheet);
    if let Some(data) = totals.finish().map_err(fail)? {
        workbook.push_worksheet(data);
    }
    let bytes = workbook.save_to_buffer().map_err(fail)?;
    Ok(Output { bytes, warnings: skipped_warning(skipped, "XLSX") })
}

/// The sheet holding the charts' totals, a table per chart one below the other, which the
/// charts on the report's sheet are drawn from.
struct ChartSheet {
    sheet: Worksheet,
    name: String,
    /// The heading of a column of stack totals, in the report's language.
    total: &'static str,
    /// The next table's first row, and how many charts were written.
    next: u32,
    charts: usize,
    /// The longest text in each column, in characters.
    widths: Vec<usize>,
}

impl ChartSheet {
    /// The sheet, named in the report's language (never as the report's sheet).
    fn new(report_sheet: &str, locale: &str) -> Self {
        let style = reportcraft_model::locale_or_default(locale);
        let word = style.chart_data;
        let name = if word.eq_ignore_ascii_case(report_sheet) { format!("{word} 2") } else { word.to_owned() };
        Self { sheet: Worksheet::new(), name, total: style.total, next: 0, charts: 0, widths: Vec::new() }
    }

    /// Writes the totals of the chart `frame` (`data`) below the previous chart's, and returns a
    /// native chart of them as large as the frame; `None` when the chart has nothing to show.
    fn chart(&mut self, frame: &Item, data: &ChartData) -> Result<Option<Chart>> {
        let fail = |e: rust_xlsxwriter::XlsxError| Error::Invalid(format!("XLSX: {e}"));
        if data.categories.is_empty() || data.series.is_empty() {
            return Ok(None);
        }
        let too_large = || Error::TooLarge("the report has more chart totals than a spreadsheet holds".into());
        let lines = u32::try_from(data.categories.len() + 3).map_err(|_| too_large())?;
        if usize::try_from(self.next.saturating_add(lines)).map_or(true, |end| end > MAX_ROWS) || data.series.len() + 3 >= MAX_COLUMNS {
            return Err(too_large());
        }
        let bold = XFormat::new().set_bold();
        let mut row = self.next;
        if let Some(title) = &data.title {
            self.text(row, 0, title, Some(&bold)).map_err(fail)?;
            row += 1;
        }
        // The headings: the category field, then each series (the value field when there's one),
        // a scatter's after its value across.
        let header = row;
        let scatter = data.x.as_ref().filter(|_| data.kind == ChartKind::Scatter);
        self.text(header, 0, &data.category, Some(&bold)).map_err(fail)?;
        for (j, name) in data.series.iter().enumerate() {
            // A field's values, or several value fields; one unnamed series is the value's.
            let name = if data.series_field.is_some() || data.series.len() > 1 { name } else { &data.value };
            if let Some(x) = scatter {
                self.text(header, column(2 * j), &x.value, Some(&bold)).map_err(fail)?;
            }
            self.text(header, value_column(data, j), name, Some(&bold)).map_err(fail)?;
        }
        let number_of = |format: Option<&Format>| format.and_then(excel_format).map_or_else(XFormat::new, |code| XFormat::new().set_num_format(code));
        let (number, across) = (number_of(data.format.as_ref()), number_of(scatter.and_then(|x| x.format.as_ref())));
        for (i, (name, totals)) in data.categories.iter().zip(&data.totals).enumerate() {
            let r = header + 1 + u32::try_from(i).map_err(|_| too_large())?;
            self.text(r, 0, name, None).map_err(fail)?;
            for (j, total) in totals.iter().enumerate() {
                let Some(v) = total.filter(|v| v.is_finite()) else { continue };
                if let Some(x) = scatter.and_then(|x| x.totals.get(i)).and_then(|row| row.get(j).copied().flatten()).filter(|v| v.is_finite()) {
                    self.sheet.write_number_with_format(r, column(2 * j), x, &across).map_err(fail)?;
                }
                self.sheet.write_number_with_format(r, value_column(data, j), v, &number).map_err(fail)?;
            }
        }
        // Stacked bars with their values: each stack's total (its parts added up) in a column of its
        // own, which a line with no stroke carries over the stack, as the layout writes it.
        let stack_totals = (data.kind == ChartKind::Bar && data.stacked && !data.percent && data.values).then(|| column(data.series.len()));
        if let Some(tc) = stack_totals {
            self.text(header, tc, self.total, Some(&bold)).map_err(fail)?;
            for (i, totals) in data.totals.iter().enumerate() {
                let parts: Vec<f64> = totals.iter().flatten().copied().filter(|v| v.is_finite()).collect();
                if !parts.is_empty() {
                    let r = header + 1 + u32::try_from(i).map_err(|_| too_large())?;
                    self.sheet.write_number_with_format(r, tc, parts.iter().sum::<f64>(), &number).map_err(fail)?;
                }
            }
        }
        // A line on its own scale: its totals in a column of their own, after the stacks'.
        let line = data.line.as_ref().map(|line| (line, column(data.series.len() + usize::from(stack_totals.is_some()))));
        if let Some((line, lc)) = line {
            self.text(header, lc, &line.value, Some(&bold)).map_err(fail)?;
            let number = line.format.as_ref().and_then(excel_format).map_or_else(XFormat::new, |code| XFormat::new().set_num_format(code));
            for (i, total) in line.totals.iter().enumerate() {
                if let Some(v) = total.filter(|v| v.is_finite()) {
                    let r = header + 1 + u32::try_from(i).map_err(|_| too_large())?;
                    self.sheet.write_number_with_format(r, lc, v, &number).map_err(fail)?;
                }
            }
        }
        let (first, last) = (header + 1, header + u32::try_from(data.categories.len()).map_err(|_| too_large())?);
        self.next = last + 2;
        self.charts += 1;
        let place = (self.name.as_str(), header, first, last);
        let mut chart = native_chart(data, place, (frame.width_mm, frame.height_mm));
        // What is drawn over the bars or lines, as lines of a chart combined with theirs: the
        // stacks' totals, then the line on the scale on the right.
        let mut over = Chart::new(ChartType::Line);
        if let Some(tc) = stack_totals {
            stack_total_series(&mut over, data, place, tc);
        }
        if let Some((line, lc)) = line {
            line_series(&mut over, (data, line), place, lc);
            right_axis(&mut chart, data, line);
        }
        if stack_totals.is_some() || line.is_some() {
            chart.combine(&over);
        }
        if stack_totals.is_some() {
            chart.legend().delete_entries(&[data.series.len()]);
        }
        Ok(Some(chart))
    }

    /// A text cell, its length counted for the column's width.
    fn text(&mut self, row: u32, col: u16, text: &str, format: Option<&XFormat>) -> std::result::Result<(), rust_xlsxwriter::XlsxError> {
        let col_index = usize::from(col);
        if self.widths.len() <= col_index {
            self.widths.resize(col_index + 1, 0);
        }
        if let Some(w) = self.widths.get_mut(col_index) {
            *w = (*w).max(text.chars().count());
        }
        match format {
            Some(f) => self.sheet.write_string_with_format(row, col, text, f)?,
            None => self.sheet.write_string(row, col, text)?,
        };
        Ok(())
    }

    /// The sheet, its columns as wide as their texts, when a chart was written on it.
    fn finish(mut self) -> std::result::Result<Option<Worksheet>, rust_xlsxwriter::XlsxError> {
        if self.charts == 0 {
            return Ok(None);
        }
        self.sheet.set_name(&self.name)?;
        for (c, w) in self.widths.iter().enumerate() {
            let width = (*w + 2).clamp(10, 60);
            self.sheet.set_column_width(u16::try_from(c).unwrap_or(u16::MAX), width as f64)?;
        }
        Ok(Some(self.sheet))
    }
}

/// The column of series `j` on the sheet of chart totals (the categories are in the first).
fn column(j: usize) -> u16 {
    u16::try_from(j + 1).unwrap_or(u16::MAX)
}

/// The column of series `j`'s totals: a scatter's after each series' totals across.
fn value_column(data: &ChartData, j: usize) -> u16 {
    if data.kind == ChartKind::Scatter && data.x.is_some() { column(2 * j + 1) } else { column(j) }
}

/// A sheet's name as a formula writes it.
fn sheet_ref(name: &str) -> String {
    format!("'{}'", name.replace('\'', "''"))
}

/// A colour of the layout (`#rgb` or `#rrggbb`) for a chart; black when it isn't one.
fn chart_colour(colour: &str) -> rust_xlsxwriter::Color {
    let c = reportcraft_model::Color::parse(colour).unwrap_or(reportcraft_model::Color(0, 0, 0));
    rust_xlsxwriter::Color::RGB((u32::from(c.0) << 16) | (u32::from(c.1) << 8) | u32::from(c.2))
}

/// The light grey of a chart's gridlines, as the layout draws them.
const GRIDLINE: u32 = 0x00d9_d9d9;
/// A data label on a faded part of a stack (nearly white), as the layout writes it.
const DARK_LABEL: u32 = 0x0033_3333;

/// A native chart of `data`, whose totals are on the sheet `name`: headings on row `header`,
/// categories from row `first` to row `last`. `size` is the chart's box in millimetres.
fn native_chart(data: &ChartData, (name, header, first, last): (&str, u32, u32, u32), (width_mm, height_mm): (f64, f64)) -> Chart {
    let mut chart = Chart::new(match (data.kind, data.stacked) {
        // Excel works the shares out itself from the totals.
        (ChartKind::Bar, true) if data.percent => ChartType::ColumnPercentStacked,
        (ChartKind::Bar, true) => ChartType::ColumnStacked,
        (ChartKind::Bar, false) => ChartType::Column,
        (ChartKind::Line, _) => ChartType::Line,
        (ChartKind::Pie, _) => ChartType::Pie,
        (ChartKind::Scatter, _) => ChartType::Scatter,
    });
    if data.kind == ChartKind::Scatter {
        scatter_series(&mut chart, data, (name, header, first, last));
    }
    let code = data.format.as_ref().and_then(excel_format);
    let drawn = if data.kind == ChartKind::Scatter { 0 } else { data.series.len() };
    for (j, base) in data.series.iter().take(drawn).enumerate().map(|(j, _)| (j, data.series_colours.get(j).map_or("#000000", String::as_str))) {
        let c = column(j);
        let parts: Vec<&str> = data.colours.iter().map(|row| row.get(j).map_or(base, String::as_str)).collect();
        let series = chart.add_series();
        series.set_categories((name, first, 0, last, 0)).set_values((name, first, c, last, c)).set_name((name, header, c));
        match data.kind {
            ChartKind::Bar => {
                series.set_format(ChartFormat::new().set_solid_fill(ChartSolidFill::new().set_color(chart_colour(base))).set_no_line());
                let fill =
                    |colour: &str| ChartFormat::new().set_solid_fill(ChartSolidFill::new().set_color(chart_colour(colour))).set_no_line().clone();
                set_points(series, &parts, base, fill);
                if j == 0 {
                    // Bars take 70 % of a category's width, as the layout draws them.
                    let gap = if data.stacked { 43 } else { (43 * data.series.len()).min(500) };
                    series.set_gap(u16::try_from(gap).unwrap_or(500));
                    if !data.stacked {
                        series.set_overlap(0);
                    }
                }
            }
            ChartKind::Line => line_look(series, base, &parts),
            ChartKind::Pie => {
                // Each wedge in its colour; their shares written on them, as the legend has them.
                let points: Vec<ChartPoint> = parts
                    .iter()
                    .map(|colour| {
                        ChartPoint::new().set_format(ChartFormat::new().set_solid_fill(ChartSolidFill::new().set_color(chart_colour(colour))))
                    })
                    .collect();
                series.set_points(&points);
                series.set_data_label(ChartDataLabel::new().show_percentage().set_num_format("0.0%"));
            }
            ChartKind::Scatter => {}
        }
        if data.values && data.kind != ChartKind::Pie {
            let mut label = ChartDataLabel::new();
            label.show_value().set_font(ChartFont::new().set_size(7));
            if let Some(code) = &code {
                label.set_num_format(code);
            }
            if data.stacked {
                // White inside the parts; dark on a part the viewer's filter fades, nearly white.
                label.set_position(ChartDataLabelPosition::Center).set_font(ChartFont::new().set_size(7).set_color(0x00ff_ffff));
                if parts.iter().any(|c| *c != base) {
                    let mut dark = label.clone();
                    dark.set_font(ChartFont::new().set_size(7).set_color(DARK_LABEL));
                    let custom: Vec<ChartDataLabel> = parts.iter().map(|c| if *c == base { ChartDataLabel::new() } else { dark.clone() }).collect();
                    series.set_custom_data_labels(&custom);
                }
            }
            series.set_data_label(&label);
        }
    }
    match &data.title {
        Some(title) => {
            chart.title().set_name(title).set_font(ChartFont::new().set_size(9).set_bold());
        }
        None => {
            chart.title().set_hidden();
        }
    }
    // The legend where the chart has it: right of a pie, above series (and a line), none for
    // one series alone.
    let several = data.series_field.is_some() || data.series.len() > 1 || data.line.is_some();
    let side = match data.kind {
        ChartKind::Pie => Some(data.legend.unwrap_or(LegendPosition::Right)),
        _ if several => Some(data.legend.unwrap_or(LegendPosition::Top)),
        _ => None,
    };
    let position = match side {
        Some(LegendPosition::Top) => Some(ChartLegendPosition::Top),
        Some(LegendPosition::Bottom) => Some(ChartLegendPosition::Bottom),
        Some(LegendPosition::Left) => Some(ChartLegendPosition::Left),
        Some(LegendPosition::Right) => Some(ChartLegendPosition::Right),
        Some(LegendPosition::Hidden) | None => None,
    };
    match position {
        Some(position) => {
            chart.legend().set_position(position).set_font(ChartFont::new().set_size(8));
        }
        None => {
            chart.legend().set_hidden();
        }
    }
    if data.kind == ChartKind::Scatter {
        scatter_axes(&mut chart, data);
    } else if data.kind != ChartKind::Pie {
        chart.x_axis().set_font(ChartFont::new().set_size(7));
        if data.axis {
            let axis = chart.y_axis();
            axis.set_font(ChartFont::new().set_size(7)).set_major_gridlines(true).set_major_gridlines_line(ChartLine::new().set_color(GRIDLINE));
            if data.percent {
                axis.set_num_format("0%");
            } else if let Some(code) = &code {
                axis.set_num_format(code);
            }
        } else {
            chart.y_axis().set_hidden(true).set_major_gridlines(false);
        }
    }
    chart.set_width(px(width_mm).max(1)).set_height(px(height_mm).max(1));
    chart
}

/// A scatter's series: each series' points (its totals across and up, columns `2j` and `2j + 1`
/// of the chart's table) as round markers in its colour, each named by its category (the
/// table's first column) when the chart writes its values.
fn scatter_series(chart: &mut Chart, data: &ChartData, (name, header, first, last): (&str, u32, u32, u32)) {
    let sheet = sheet_ref(name);
    for (j, colour) in data.series_colours.iter().enumerate() {
        let (xc, yc) = (column(2 * j), column(2 * j + 1));
        let series = chart.add_series();
        series.set_categories((name, first, xc, last, xc)).set_values((name, first, yc, last, yc)).set_name((name, header, yc));
        let mut fill = ChartFormat::new().set_solid_fill(ChartSolidFill::new().set_color(chart_colour(colour))).set_no_line().clone();
        series.set_marker(ChartMarker::new().set_type(ChartMarkerType::Circle).set_size(5).set_format(&mut fill));
        if data.values {
            let names: Vec<ChartDataLabel> = (first..=last)
                .map(|r| {
                    ChartDataLabel::new()
                        .set_value(&format!("={sheet}!$A${}", r + 1))
                        .set_position(ChartDataLabelPosition::Right)
                        .set_font(ChartFont::new().set_size(7))
                        .to_custom()
                })
                .collect();
            series.set_custom_data_labels(&names);
        }
    }
}

/// A scatter's scales: across and up, each named by its field and written in its format, with
/// gridlines; hidden without the chart's value scale.
fn scatter_axes(chart: &mut Chart, data: &ChartData) {
    if !data.axis {
        chart.x_axis().set_hidden(true);
        chart.y_axis().set_hidden(true).set_major_gridlines(false);
        return;
    }
    let grid = ChartLine::new().set_color(GRIDLINE).clone();
    let small = ChartFont::new().set_size(7).clone();
    let across = data.x.as_ref();
    let axis = chart.x_axis();
    axis.set_font(&small).set_major_gridlines(true).set_major_gridlines_line(&grid).set_name_font(&small);
    if let Some(x) = across {
        axis.set_name(&x.value);
        if let Some(code) = x.format.as_ref().and_then(excel_format) {
            axis.set_num_format(code);
        }
    }
    let axis = chart.y_axis();
    axis.set_font(&small).set_major_gridlines(true).set_major_gridlines_line(&grid).set_name(&data.value).set_name_font(&small);
    if let Some(code) = data.format.as_ref().and_then(excel_format) {
        axis.set_num_format(code);
    }
}

/// A line series in `base` colour, 1.5 points wide with square markers, its points in their
/// colours (`parts`: faded where a viewer's filter leaves them out), as the layout draws them.
fn line_look(series: &mut rust_xlsxwriter::ChartSeries, base: &str, parts: &[&str]) {
    let line = |colour: &str| ChartFormat::new().set_line(ChartLine::new().set_color(chart_colour(colour)).set_width(1.5)).clone();
    series.set_format(&mut line(base));
    let mut marker_fill = ChartFormat::new().set_solid_fill(ChartSolidFill::new().set_color(chart_colour(base))).set_no_line().clone();
    series.set_marker(ChartMarker::new().set_type(ChartMarkerType::Square).set_size(4).set_format(&mut marker_fill));
    set_points(series, parts, base, line);
}

/// The chart's line (column `lc` of its table) on the secondary axis, on the right: as the
/// layout draws it, its values written over its points when the chart writes its values.
fn line_series(over: &mut Chart, (data, line): (&ChartData, &LineData), (name, header, first, last): (&str, u32, u32, u32), lc: u16) {
    let series = over.add_series();
    series.set_categories((name, first, 0, last, 0)).set_values((name, first, lc, last, lc)).set_name((name, header, lc)).set_secondary_axis(true);
    let parts: Vec<&str> = line.colours.iter().map(String::as_str).collect();
    line_look(series, &line.colour, &parts);
    if data.values {
        let mut label = ChartDataLabel::new();
        label.show_value().set_position(ChartDataLabelPosition::Above).set_font(ChartFont::new().set_size(7));
        if let Some(code) = line.format.as_ref().and_then(excel_format) {
            label.set_num_format(code);
        }
        series.set_data_label(&label);
    }
}

/// The line's scale, on the right: in its format, without gridlines (those are the scale's on
/// the left); hidden with the chart's value scale.
fn right_axis(chart: &mut Chart, data: &ChartData, line: &LineData) {
    let axis = chart.y2_axis();
    if data.axis {
        axis.set_font(ChartFont::new().set_size(7));
        if let Some(code) = line.format.as_ref().and_then(excel_format) {
            axis.set_num_format(code);
        }
    } else {
        axis.set_hidden(true);
    }
}

/// Carries each stack's total (column `tc` of the chart's table) over its stack: a series of
/// `line` with neither stroke nor markers, its values written above its points (under them for
/// a stack with no part above zero), to be left out of the legend.
fn stack_total_series(line: &mut Chart, data: &ChartData, (name, header, first, last): (&str, u32, u32, u32), tc: u16) {
    let mut label = ChartDataLabel::new();
    label.show_value().set_position(ChartDataLabelPosition::Above).set_font(ChartFont::new().set_size(7));
    if let Some(code) = data.format.as_ref().and_then(excel_format) {
        label.set_num_format(code);
    }
    let series = line.add_series();
    series
        .set_categories((name, first, 0, last, 0))
        .set_values((name, first, tc, last, tc))
        .set_name((name, header, tc))
        .set_format(ChartFormat::new().set_no_line())
        .set_marker(ChartMarker::new().set_none())
        .set_data_label(&label);
    let below: Vec<bool> = data.totals.iter().map(|row| !row.iter().flatten().any(|v| *v > 0.0) && row.iter().flatten().any(|v| *v < 0.0)).collect();
    if below.iter().any(|b| *b) {
        let mut under = label.clone();
        under.set_position(ChartDataLabelPosition::Below);
        series.set_custom_data_labels(&below.iter().map(|b| if *b { under.clone() } else { ChartDataLabel::new() }).collect::<Vec<_>>());
    }
}

/// Gives the points of `series` whose colour isn't the series' own their colour (the parts a
/// viewer's filter fades in a highlighted chart).
fn set_points(series: &mut rust_xlsxwriter::ChartSeries, parts: &[&str], base: &str, format: impl Fn(&str) -> ChartFormat) {
    if parts.iter().all(|c| *c == base) {
        return;
    }
    let points: Vec<ChartPoint> =
        parts.iter().map(|c| if *c == base { ChartPoint::new() } else { ChartPoint::new().set_format(&mut format(c)) }).collect();
    series.set_points(&points);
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

/// One sheet row: a line of text and the pictures and charts placed on it.
struct Row<'a> {
    top_mm: f64,
    items: Vec<&'a Item>,
    pictures: Vec<Placed>,
    /// Charts: their frame and totals.
    charts: Vec<(&'a Item, &'a ChartData)>,
}

impl Row<'_> {
    fn new(top_mm: f64) -> Self {
        Self { top_mm, items: Vec::new(), pictures: Vec::new(), charts: Vec::new() }
    }

    /// The boxes `(x, y, width, height)` of the pictures and charts placed on the row.
    fn boxes(&self) -> impl Iterator<Item = (f64, f64, f64, f64)> + '_ {
        let pictures = self.pictures.iter().map(|p| (p.x_mm, p.y_mm, p.width_mm, p.height_mm));
        pictures.chain(self.charts.iter().map(|(f, _)| (f.x_mm, f.y_mm, f.width_mm, f.height_mm)))
    }
}

/// The document's lines of text as rows, page after page, with each picture (images and
/// barcodes) and chart on the first line of its page that starts within its height, or on a row
/// of its own; and how many drawn items are left out (lines, boxes, damaged pictures). The
/// items drawing a chart are left out: the sheet gets a chart of its own from its frame.
fn sheet_rows(doc: &Document) -> (Vec<Row<'_>>, usize) {
    let mut rows = Vec::new();
    let mut skipped = 0;
    let mut pngs = Pngs::new();
    for page in &doc.pages {
        let own = || page.items.iter().filter(|it| it.chart.is_none());
        let (lines, shapes) = page_lines(own());
        let mut page_rows: Vec<Row<'_>> = lines.into_iter().map(|items| Row { top_mm: items_top(&items), items, ..Row::new(0.0) }).collect();
        let mut drawn = 0;
        for p in own().filter_map(|it| placed(it, &mut pngs)) {
            drawn += 1;
            if let Some(r) = row_at(&mut page_rows, p.y_mm, p.height_mm) {
                r.pictures.push(p);
            }
        }
        for it in &page.items {
            if let Some(ChartPart::Frame(data)) = &it.chart
                && let Some(r) = row_at(&mut page_rows, it.y_mm, it.height_mm)
            {
                r.charts.push((it, data));
            }
        }
        skipped += shapes.saturating_sub(drawn);
        rows.extend(page_rows);
    }
    (rows, skipped)
}

/// Where a line's first item starts.
fn items_top(items: &[&Item]) -> f64 {
    items.first().map_or(0.0, |it| it.y_mm)
}

/// The row a picture or chart from `y` down `height` millimetres goes on: the first line that
/// starts within its height, else a new row of its own at its top.
fn row_at<'r, 'a>(rows: &'r mut Vec<Row<'a>>, y: f64, height: f64) -> Option<&'r mut Row<'a>> {
    let at = match rows.iter().position(|r| r.top_mm >= y - SAME_LINE_MM && r.top_mm < y + height) {
        Some(i) => i,
        None => {
            let at = rows.partition_point(|r| r.top_mm <= y);
            rows.insert(at, Row::new(y));
            at
        }
    };
    rows.get_mut(at)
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
