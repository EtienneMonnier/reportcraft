//! Cross-tabs drawn as items: a header line with the column values, one line per row value,
//! each cell the total of its rows, totals on the right and at the bottom, a frame and rules.
//! Cells keep their typed value, so a spreadsheet gets numbers. A cross-tab fits its element's
//! height (`draw`), or grows: the layout draws it in parts, page after page (`Table::part`).

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use reportcraft_core::{RowSet, Value};
use reportcraft_model::{AggregateFn, Align, Content, Element, LocaleStyle, MAX_CROSSTAB_COLUMNS, TextStyle};

use crate::{Cell, Item, Pick, Shape, aggregate, format, key, named, row_of};

const MM_PER_PT: f64 = 25.4 / 72.0;
/// Most lines a cross-tab draws when it fits its height, whatever that height.
const MAX_LINES: usize = 500;
/// Most lines of a cross-tab that grows: the rest are summed up in a "… +N" line.
pub(crate) const MAX_GROWN_LINES: usize = 10_000;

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

/// A cross-tab worked out over its rows: the values of its lines and columns, and the rows of
/// each cell. Totals are worked out as lines are drawn.
pub(crate) struct Table<'a> {
    el: &'a Element,
    set: &'a RowSet,
    locale: &'a LocaleStyle,
    /// The fields of its lines and columns (what their headings pick).
    fields: (&'a str, &'a str),
    function: AggregateFn,
    totals: bool,
    /// The column of the field totalled.
    value: usize,
    lines: Vec<String>,
    columns: Vec<String>,
    /// The rows of each cell that has some, by line and column.
    cells: HashMap<(usize, usize), Vec<usize>>,
    /// Every row, for the grand total.
    rows: &'a [usize],
}

impl<'a> Table<'a> {
    /// The cross-tab of `el` over `rows` of `set`; `None` when it isn't one, or names a field the
    /// rows don't have.
    pub(crate) fn new(el: &'a Element, set: &'a RowSet, rows: &'a [usize], locale: &'a LocaleStyle) -> Option<Self> {
        let Content::Crosstab { rows: down, columns: across, value, function, totals } = &el.content else { return None };
        let (Some(rc), Some(cc), Some(vc)) = (set.column_index(down), set.column_index(across), set.column_index(value)) else { return None };
        let lines = keys(set, rows, rc);
        let mut columns = keys(set, rows, cc);
        columns.truncate(MAX_CROSSTAB_COLUMNS);
        let mut cells: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        {
            let line_of: HashMap<&str, usize> = lines.iter().enumerate().map(|(i, k)| (k.as_str(), i)).collect();
            let column_of: HashMap<&str, usize> = columns.iter().enumerate().map(|(j, k)| (k.as_str(), j)).collect();
            for &r in rows {
                let row = row_of(set, r);
                let (line, column) = (key(set.value(row, rc)), key(set.value(row, cc)));
                if let (Some(&i), Some(&j)) = (line_of.get(line.as_str()), column_of.get(column.as_str())) {
                    cells.entry((i, j)).or_default().push(r);
                }
            }
        }
        Some(Table { el, set, locale, fields: (down, across), function: *function, totals: *totals, value: vc, lines, columns, cells, rows })
    }

    /// How many lines it has between its header and its totals line.
    pub(crate) fn len(&self) -> usize {
        self.lines.len()
    }

    /// Whether it ends with a totals line.
    pub(crate) fn has_totals(&self) -> bool {
        self.totals
    }

    /// The height of each of its lines.
    pub(crate) fn line_mm(&self) -> f64 {
        self.el.style.size_pt * 1.2 * MM_PER_PT + 1.0
    }

    /// The total of `members` (rows of the set).
    fn total(&self, members: impl Iterator<Item = usize>) -> Value {
        aggregate(self.function, members.map(|r| self.set.value(row_of(self.set, r), self.value)))
    }

    /// The cross-tab's header, its lines `lines` and, when `more` lines are left out, a line
    /// saying how many; then its totals line when `last` (and it has one): drawn from the top
    /// left corner `(x0, y0)`, `width` wide, framed. Also the height they take.
    pub(crate) fn part(&self, (x0, y0, width): (f64, f64, f64), lines: Range<usize>, more: usize, last: bool) -> (Vec<Item>, f64) {
        let el = self.el;
        let line_mm = self.line_mm();
        let first = (width * 0.3).max(15.0).min(width);
        let n = self.columns.len() + usize::from(self.totals);
        let col_w = if n == 0 { 0.0 } else { (width - first) / n as f64 };
        let totals_x = x0 + first + self.columns.len() as f64 * col_w;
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
            let shown = format::write(&v, if self.function == AggregateFn::Count { None } else { el.format.as_ref() }, self.locale);
            let keep = matches!(v, Value::Int(_) | Value::Number(_));
            (shown, style(bold, Align::Right), keep.then(|| Cell { value: v, format: el.format.clone() }))
        };
        let pick = |field: &str, value: &str| Some(Pick { field: field.to_owned(), value: value.to_owned(), choices: None });
        // Header: a column's heading picks its value of the columns' field (a click filters on it).
        for (j, k) in self.columns.iter().enumerate() {
            let x = x0 + first + j as f64 * col_w;
            text(x, 0, col_w, named(k, self.locale.blank).to_owned(), style(true, Align::Right), (None, pick(self.fields.1, k)));
        }
        if self.totals {
            text(totals_x, 0, col_w, self.locale.total.to_owned(), style(true, Align::Right), (None, None));
        }
        // Body.
        let mut line = 1;
        for i in lines {
            let Some(k) = self.lines.get(i) else { break };
            text(x0, line, first, named(k, self.locale.blank).to_owned(), style(false, Align::Left), (None, pick(self.fields.0, k)));
            for j in 0..self.columns.len() {
                if let Some(members) = self.cells.get(&(i, j)) {
                    let (t, st, cell) = number(self.total(members.iter().copied()), false);
                    text(x0 + first + j as f64 * col_w, line, col_w, t, st, (cell, None));
                }
            }
            if self.totals {
                let all = (0..self.columns.len()).filter_map(|j| self.cells.get(&(i, j))).flatten().copied();
                let (t, st, cell) = number(self.total(all), true);
                text(totals_x, line, col_w, t, st, (cell, None));
            }
            line += 1;
        }
        if more > 0 {
            text(x0, line, width, format!("… +{more}"), style(false, Align::Left), (None, None));
            line += 1;
        }
        // Totals at the bottom.
        let totals_line = line;
        let bottom = last && self.totals;
        if bottom {
            text(x0, line, first, self.locale.total.to_owned(), style(true, Align::Left), (None, None));
            for j in 0..self.columns.len() {
                let column = (0..self.lines.len()).filter_map(|i| self.cells.get(&(i, j))).flatten().copied();
                let (t, st, cell) = number(self.total(column), true);
                text(x0 + first + j as f64 * col_w, line, col_w, t, st, (cell, None));
            }
            let (t, st, cell) = number(self.total(self.rows.iter().copied()), true);
            text(totals_x, line, col_w, t, st, (cell, None));
            line += 1;
        }
        // Frame and rules.
        let height = line as f64 * line_mm;
        let rule = |x: f64, y: f64, w: f64, h: f64, shape: Shape| Item {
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
        };
        let line_shape = || Shape::Line { thickness_mm: 0.2, color: "#888888".into() };
        items.push(rule(x0, y0, width, height, Shape::Rect { border_mm: 0.2, border_color: "#888888".into(), fill: None }));
        items.push(rule(x0, y0 + line_mm, width, 0.0, line_shape()));
        items.push(rule(x0 + first, y0, 0.0, height, line_shape()));
        if self.totals {
            if bottom {
                items.push(rule(x0, y0 + totals_line as f64 * line_mm, width, 0.0, line_shape()));
            }
            items.push(rule(totals_x, y0, 0.0, height, line_shape()));
        }
        (items, height)
    }
}

/// How much of a cross-tab that grows goes into a part `room` lines high (below its header),
/// when `left` of its lines are still to be drawn, followed by `end` lines (a "… +N" line, its
/// totals line): how many of its lines, and whether the end comes too. The end comes with the
/// last line, never alone; a part `fresh` at the top of a page or column takes at least a line,
/// so that a page too short for more still moves the cross-tab on.
pub(crate) fn part_lines(left: usize, end: usize, room: usize, fresh: bool) -> (usize, bool) {
    if left + end <= room {
        return (left, true);
    }
    // The end needs the last line with it: one line less, so that it has one on the next page.
    let take = room.min(left.saturating_sub(1));
    if take > 0 || !fresh {
        return (take, false);
    }
    // A fresh page with no room for a line and the end: a line anyway, or the end alone.
    if left > 1 { (1, false) } else { (left, true) }
}

/// The cross-tab of `el` in `area` (its box's top-left corner on the page, and its width), fitted
/// to its height: lines that don't fit are summed up in a "… +N" line.
pub(crate) fn draw(el: &Element, set: &RowSet, summary: &[usize], area: (f64, f64, f64), locale: &LocaleStyle) -> Vec<Item> {
    let Some(table) = Table::new(el, set, summary, locale) else { return Vec::new() };
    let fits = ((el.height_mm / table.line_mm()).floor() as usize).min(MAX_LINES);
    let body = fits.saturating_sub(1 + usize::from(table.has_totals()));
    let count = table.len();
    let shown = if count > body { body.saturating_sub(1) } else { count };
    table.part(area, 0..shown, count - shown, true).0
}

#[cfg(test)]
mod tests {
    use super::part_lines;

    #[test]
    fn a_part_holds_the_lines_that_fit_and_the_end_only_with_the_last() {
        // Everything fits: the 10 lines and the totals line.
        assert_eq!(part_lines(10, 1, 11, false), (10, true));
        // 6 lines of room: 6 lines, the rest on the next page.
        assert_eq!(part_lines(10, 1, 6, false), (6, false));
        // Room for every line but not the totals: the last line goes on with them.
        assert_eq!(part_lines(10, 1, 10, false), (9, false));
        assert_eq!(part_lines(1, 1, 1, false), (0, false));
        // No room at the bottom of a page: on to the next.
        assert_eq!(part_lines(10, 1, 0, false), (0, false));
        // A page too short for a line and the totals still moves on: a line, or the end alone.
        assert_eq!(part_lines(10, 1, 0, true), (1, false));
        assert_eq!(part_lines(1, 1, 1, true), (1, true));
        assert_eq!(part_lines(0, 1, 0, true), (0, true));
        // No totals line: the lines that fit.
        assert_eq!(part_lines(10, 0, 10, false), (10, true));
        assert_eq!(part_lines(10, 0, 4, false), (4, false));
    }
}
