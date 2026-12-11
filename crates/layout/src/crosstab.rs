//! Cross-tabs drawn as items: a header line with the column values, one line per row value,
//! each cell the total of its rows, totals on the right and at the bottom, a frame and rules.
//! Cells keep their typed value, so a spreadsheet gets numbers.

use std::collections::{HashMap, HashSet};

use reportcraft_core::{RowSet, Value};
use reportcraft_model::{AggregateFn, Align, Content, Element, LocaleStyle, MAX_CROSSTAB_COLUMNS, TextStyle};

use crate::{Cell, Item, Pick, Shape, aggregate, format, key, named, row_of};

const MM_PER_PT: f64 = 25.4 / 72.0;
/// Most lines a cross-tab draws, whatever its height.
const MAX_LINES: usize = 500;

/// The keys of the distinct values of column `c` over `rows`, in the values' ascending order,
/// a blank one last (as spreadsheets list it).
fn keys(set: &RowSet, rows: &[usize], c: usize) -> Vec<String> {
    let mut v: Vec<&Value> = rows.iter().map(|&r| set.value(row_of(set, r), c)).collect();
    v.sort_by(|a, b| a.sort_cmp(b));
    let mut seen = HashSet::new();
    let mut keys: Vec<String> = v.into_iter().map(key).filter(|k| seen.insert(k.clone())).collect();
    if let Some(at) = keys.iter().position(String::is_empty) {
        let blank = keys.remove(at);
        keys.push(blank);
    }
    keys
}

/// The cross-tab of `el` in `area` (its box's top-left corner on the page, and its width).
pub(crate) fn draw(el: &Element, set: &RowSet, summary: &[usize], area: (f64, f64, f64), locale: &LocaleStyle) -> Vec<Item> {
    let Content::Crosstab { rows, columns, value, function, totals } = &el.content else { return Vec::new() };
    let (Some(rc), Some(cc), Some(vc)) = (set.column_index(rows), set.column_index(columns), set.column_index(value)) else { return Vec::new() };
    let row_keys = keys(set, summary, rc);
    let mut col_keys = keys(set, summary, cc);
    col_keys.truncate(MAX_CROSSTAB_COLUMNS);
    // The rows of each cell, line and column.
    let mut cells: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for &r in summary {
        let row = row_of(set, r);
        cells.entry((key(set.value(row, rc)), key(set.value(row, cc)))).or_default().push(r);
    }
    let total_of = |members: &mut dyn Iterator<Item = usize>| {
        aggregate(*function, members.map(|r| set.value(row_of(set, r), vc)).collect::<Vec<_>>().into_iter())
    };
    let line_mm = el.style.size_pt * 1.2 * MM_PER_PT + 1.0;
    let (x0, y0, width) = area;
    let first = (width * 0.3).max(15.0).min(width);
    let n = col_keys.len() + usize::from(*totals);
    let col_w = if n == 0 { 0.0 } else { (width - first) / n as f64 };
    let fits = ((el.height_mm / line_mm).floor() as usize).min(MAX_LINES);
    let body = fits.saturating_sub(1 + usize::from(*totals));
    let shown = if row_keys.len() > body { body.saturating_sub(1) } else { row_keys.len() };
    let style = |bold: bool, align: Align| TextStyle { bold, align, ..el.style };
    let mut items = Vec::new();
    let mut text = |x: f64, line: usize, w: f64, t: String, st: TextStyle, (cell, pick): (Option<Cell>, Option<Pick>)| {
        items.push(Item {
            x_mm: x + 0.8,
            y_mm: y0 + line as f64 * line_mm + 0.5,
            width_mm: (w - 1.6).max(0.0),
            height_mm: line_mm - 1.0,
            style: st,
            text: t,
            shape: None,
            cell,
            pick,
            chart: None,
            angle: None,
        });
    };
    let number = |v: Value, bold: bool| {
        let shown = format::write(&v, if *function == AggregateFn::Count { None } else { el.format.as_ref() }, locale);
        let keep = matches!(v, Value::Int(_) | Value::Number(_));
        (shown, style(bold, Align::Right), keep.then(|| Cell { value: v, format: el.format.clone() }))
    };
    // Header: a column's heading picks its value of `columns` (a click filters on it).
    for (i, k) in col_keys.iter().enumerate() {
        text(
            x0 + first + i as f64 * col_w,
            0,
            col_w,
            named(k, locale.blank).to_owned(),
            style(true, Align::Right),
            (None, Some(Pick { field: columns.clone(), value: k.clone(), choices: None })),
        );
    }
    if *totals {
        text(x0 + first + col_keys.len() as f64 * col_w, 0, col_w, "Total".into(), style(true, Align::Right), (None, None));
    }
    // Body.
    for (line, rk) in row_keys.iter().take(shown).enumerate() {
        let line = line + 1;
        let pick = Some(Pick { field: rows.clone(), value: rk.clone(), choices: None });
        text(x0, line, first, named(rk, locale.blank).to_owned(), style(false, Align::Left), (None, pick));
        for (i, ck) in col_keys.iter().enumerate() {
            if let Some(members) = cells.get(&(rk.clone(), ck.clone())) {
                let (t, st, cell) = number(total_of(&mut members.iter().copied()), false);
                text(x0 + first + i as f64 * col_w, line, col_w, t, st, (cell, None));
            }
        }
        if *totals {
            let mut all = col_keys.iter().filter_map(|ck| cells.get(&(rk.clone(), ck.clone()))).flatten().copied();
            let (t, st, cell) = number(total_of(&mut all), true);
            text(x0 + first + col_keys.len() as f64 * col_w, line, col_w, t, st, (cell, None));
        }
    }
    let mut last = shown + 1;
    if shown < row_keys.len() {
        text(x0, last, width, format!("… {} more", row_keys.len() - shown), style(false, Align::Left), (None, None));
        last += 1;
    }
    // Totals at the bottom.
    let totals_line = last;
    if *totals {
        text(x0, last, first, "Total".into(), style(true, Align::Left), (None, None));
        for (i, ck) in col_keys.iter().enumerate() {
            let mut column = row_keys.iter().filter_map(|rk| cells.get(&(rk.clone(), ck.clone()))).flatten().copied();
            let (t, st, cell) = number(total_of(&mut column), true);
            text(x0 + first + i as f64 * col_w, last, col_w, t, st, (cell, None));
        }
        let (t, st, cell) = number(total_of(&mut summary.iter().copied()), true);
        text(x0 + first + col_keys.len() as f64 * col_w, last, col_w, t, st, (cell, None));
        last += 1;
    }
    // Frame and rules.
    let rule = |x: f64, y: f64, w: f64, h: f64| Item {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        style: TextStyle::default(),
        text: String::new(),
        shape: Some(Shape::Line { thickness_mm: 0.2, color: "#888888".into() }),
        cell: None,
        pick: None,
        chart: None,
        angle: None,
    };
    let height = last as f64 * line_mm;
    items.push(Item {
        x_mm: x0,
        y_mm: y0,
        width_mm: width,
        height_mm: height,
        style: TextStyle::default(),
        text: String::new(),
        shape: Some(Shape::Rect { border_mm: 0.2, border_color: "#888888".into(), fill: None }),
        cell: None,
        pick: None,
        chart: None,
        angle: None,
    });
    items.push(rule(x0, y0 + line_mm, width, 0.0));
    items.push(rule(x0 + first, y0, 0.0, height));
    if *totals {
        items.push(rule(x0, y0 + totals_line as f64 * line_mm, width, 0.0));
        items.push(rule(x0 + first + col_keys.len() as f64 * col_w, y0, 0.0, height));
    }
    items
}
