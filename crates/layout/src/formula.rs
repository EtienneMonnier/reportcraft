//! Formulas in a render: named formulas become columns of every row, formula elements are
//! evaluated per band against the current row and the rows the band summarises.

use std::cell::RefCell;
use std::collections::HashMap;

use chrono::NaiveDateTime;
use reportcraft_core::{Cancel, Column, Error, FieldType, Result, RowSet, Value};
use reportcraft_expr::{Env, Expr, ExprError, RunningScope, Val, evaluate, parse};
use reportcraft_model::{ParamType, ParamValue, Report};

use crate::{PRINTED_AT, Params};

/// Rows computed between two looks at the cancel flag.
const CANCEL_EVERY: usize = 1_024;

/// A data value as a formula value.
pub(crate) fn from_value(v: &Value) -> Val {
    match v {
        Value::Null => Val::Blank,
        Value::Bool(b) => Val::Bool(*b),
        Value::Int(i) => Val::Number(*i as f64),
        Value::Number(n) => Val::number(*n),
        Value::Text(t) => Val::Text(t.clone()),
    }
}

/// A formula value as a data value: numbers kept to 15 significant digits, dates as ISO text
/// (what a date format reads), errors as their text (`#DIV/0!`).
pub(crate) fn to_value(v: Val) -> Value {
    match v {
        Val::Blank => Value::Null,
        Val::Bool(b) => Value::Bool(b),
        Val::Number(n) => Value::Number(reportcraft_expr::significant(n)),
        Val::Text(t) => Value::Text(t),
        other @ (Val::Date(_) | Val::DateTime(_) | Val::Error(_)) => Value::Text(other.to_string()),
    }
}

/// The column a formula's field means: `[order.date]` is `order.date`, else `date`.
pub(crate) fn resolve(rows: &RowSet, name: &str) -> Option<usize> {
    reportcraft_expr::field_candidates(name).find_map(|n| rows.column_index(n))
}

/// A parameter's value, typed by its declaration; `name.from` and `name.to` are the ends of a
/// date range.
pub(crate) fn param(report: &Report, params: &Params, name: &str) -> Val {
    let (base, end) = match name.rsplit_once('.') {
        Some((base, end @ ("from" | "to"))) => (base, Some(end)),
        _ => (name, None),
    };
    let declared = report.parameters.iter().find(|p| p.name == base);
    let raw = params.get(base).cloned().or_else(|| declared.and_then(|p| p.default.clone()));
    let Some(raw) = raw else { return Val::Blank };
    let Some(p) = declared.filter(|p| !p.multiple) else { return Val::Text(raw) };
    match (p.parse(&raw), end) {
        (Ok(ParamValue::DateRange(from, _)), Some("from")) => Val::Date(from),
        (Ok(ParamValue::DateRange(_, to)), Some("to")) => Val::Date(to),
        (Ok(_), Some(_)) => Val::Blank,
        (Ok(ParamValue::Integer(i)), None) => Val::Number(i as f64),
        (Ok(ParamValue::Number(n)), None) => Val::number(n),
        (Ok(ParamValue::Boolean(b)), None) => Val::Bool(b),
        (Ok(ParamValue::Date(d)), None) if p.kind == ParamType::Date => Val::Date(d),
        _ => Val::Text(raw),
    }
}

/// How the report's formulas write numbers and dates as text.
pub(crate) fn locale_of(report: &Report) -> reportcraft_expr::Locale {
    let style = reportcraft_model::locale_or_default(&report.locale);
    reportcraft_expr::Locale { decimal: style.decimal, group: style.group, names: style.names }
}

/// When the report is rendered, from the render values.
pub(crate) fn now(params: &Params) -> Option<NaiveDateTime> {
    params.get(PRINTED_AT).and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|dt| dt.naive_local())
}

/// What a named formula reads: one row being computed, and the rows of its group (the
/// innermost group it falls in, or the whole report), which its totals summarise.
struct RowEnv<'a> {
    report: &'a Report,
    rows: &'a RowSet,
    row: &'a [Value],
    group: &'a [usize],
    /// The group's number, and the totals already computed for it by the call's identity.
    memo: &'a RefCell<(usize, HashMap<usize, Val>)>,
    group_number: usize,
    params: &'a Params,
    now: Option<NaiveDateTime>,
    locale: reportcraft_expr::Locale,
}

impl Env for RowEnv<'_> {
    fn field(&self, name: &str) -> Val {
        resolve(self.rows, name).map_or(Val::Error(ExprError::Name), |c| from_value(self.rows.value(self.row, c)))
    }

    fn range(&self, name: &str) -> std::result::Result<Vec<Val>, ExprError> {
        let c = resolve(self.rows, name).ok_or(ExprError::Name)?;
        Ok(self.group.iter().map(|&r| from_value(self.rows.value(self.rows.rows.get(r).map_or(&[], Vec::as_slice), c))).collect())
    }

    fn param(&self, name: &str) -> Val {
        param(self.report, self.params, name)
    }

    fn now(&self) -> Option<NaiveDateTime> {
        self.now
    }

    fn locale(&self) -> reportcraft_expr::Locale {
        self.locale
    }

    fn memo(&self, key: usize, compute: &mut dyn FnMut() -> Val) -> Val {
        if let Ok(mut m) = self.memo.try_borrow_mut() {
            if m.0 != self.group_number {
                *m = (self.group_number, HashMap::new());
            }
            if let Some(v) = m.1.get(&key) {
                return v.clone();
            }
        }
        let v = compute();
        if let Ok(mut m) = self.memo.try_borrow_mut()
            && m.0 == self.group_number
        {
            m.1.insert(key, v.clone());
        }
        v
    }
}

/// The rows of each innermost group (rows with the same values in every group field), and each
/// row's group; one group of every row without groups. Group fields are read from `rows`, so a
/// group on a named formula reads it once computed.
fn groups_of(report: &Report, rows: &RowSet) -> Result<(Vec<Vec<usize>>, Vec<usize>)> {
    let cols = report
        .groups
        .iter()
        .map(|g| resolve(rows, &g.field).ok_or_else(|| Error::NotFound(format!("group field `{}`", g.field))))
        .collect::<Result<Vec<_>>>()?;
    let mut index: HashMap<Vec<String>, usize> = HashMap::new();
    let (mut groups, mut of): (Vec<Vec<usize>>, Vec<usize>) = (Vec::new(), Vec::with_capacity(rows.rows.len()));
    for (n, row) in rows.rows.iter().enumerate() {
        // Values as the layout compares them to start a new group.
        let key: Vec<String> = cols.iter().map(|&c| format!("{:?}", rows.value(row, c))).collect();
        let g = *index.entry(key).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        if let Some(members) = groups.get_mut(g) {
            members.push(n);
        }
        of.push(g);
    }
    Ok((groups, of))
}

/// The rows with one more column per named formula, or `None` when the report has none.
/// Formulas are computed one column at a time, each after those it reads: a total reads its
/// group's values of a column already complete.
pub(crate) fn with_formulas(report: &Report, rows: &RowSet, params: &Params, cancel: &Cancel) -> Result<Option<RowSet>> {
    if report.formulas.is_empty() {
        return Ok(None);
    }
    let order = report.formula_order()?;
    let exprs = report
        .formulas
        .iter()
        .map(|f| parse(&f.expression).map_err(|e| Error::Invalid(format!("formula `{}`: {e}", f.name))))
        .collect::<Result<Vec<Expr>>>()?;
    let base = rows.columns.len();
    let width = base + report.formulas.len();
    let mut out = RowSet {
        columns: rows
            .columns
            .iter()
            .cloned()
            .chain(report.formulas.iter().map(|f| Column { name: f.name.clone(), field_type: FieldType::Text }))
            .collect(),
        rows: rows
            .rows
            .iter()
            .map(|row| {
                let mut values = Vec::with_capacity(width);
                values.extend(row.iter().take(base).cloned());
                values.resize(width, Value::Null);
                values
            })
            .collect(),
    };
    let now = now(params);
    let locale = locale_of(report);
    let all: Vec<usize> = (0..out.rows.len()).collect();
    for &i in &order {
        let Some(expr) = exprs.get(i) else { continue };
        // Groups are found once a formula needs them, when the formulas they are on are computed.
        let grouping = if expr.uses_ranges() { Some(groups_of(report, &out)?) } else { None };
        // Boxed: its address keys the totals' memo.
        let expr = Box::new(expr.clone());
        let memo = RefCell::new((usize::MAX, HashMap::new()));
        let mut column = Vec::with_capacity(out.rows.len());
        for (n, row) in out.rows.iter().enumerate() {
            if n % CANCEL_EVERY == 0 {
                cancel.check("the render")?;
            }
            let (group, group_number) = match &grouping {
                Some((groups, of)) => {
                    let g = of.get(n).copied().unwrap_or(0);
                    (groups.get(g).map_or(&[][..], Vec::as_slice), g)
                }
                None => (&all[..], 0),
            };
            let env = RowEnv { report, rows: &out, row, group, memo: &memo, group_number, params, now, locale };
            column.push(to_value(evaluate(&expr, &env)));
        }
        for (row, v) in out.rows.iter_mut().zip(column) {
            if let Some(slot) = row.get_mut(base + i) {
                *slot = v;
            }
        }
    }
    // A column's type is what its values turned out to be.
    for (i, col) in out.columns.iter_mut().enumerate().skip(base) {
        let mut kinds = out.rows.iter().filter_map(|r| r.get(i)).filter(|v| !v.is_null());
        col.field_type = match kinds.next() {
            Some(first) => {
                let t = |v: &Value| match v {
                    Value::Int(_) | Value::Number(_) => FieldType::Number,
                    Value::Bool(_) => FieldType::Bool,
                    _ => FieldType::Text,
                };
                let ty = t(first);
                if kinds.all(|v| t(v) == ty) { ty } else { FieldType::Text }
            }
            None => FieldType::Text,
        };
    }
    Ok(Some(out))
}

/// The last aggregate results, for the rows being summarised (one scope at a time: the rows of
/// a detail band's group share it), and the running totals over them.
#[derive(Default)]
pub(crate) struct Memo {
    scope: RefCell<(usize, usize, HashMap<usize, Val>)>,
    running: RefCell<Running>,
    report_running: RefCell<ReportRunning>,
}

/// Running totals over the report's rows in order (`"report"`, or starting again at a field):
/// where each row is in that order, and each field's values by function and reset field.
#[derive(Default)]
struct ReportRunning {
    order: (usize, usize),
    positions: HashMap<usize, usize>,
    values: HashMap<(usize, reportcraft_expr::Func, Option<usize>), Vec<Val>>,
}

/// Running totals over one scope's rows: where each row is in it, and each field's values.
#[derive(Default)]
struct Running {
    scope: (usize, usize),
    positions: HashMap<usize, usize>,
    values: HashMap<(usize, reportcraft_expr::Func), Vec<Val>>,
}

/// What a formula element reads: the band's current row and the rows it summarises.
pub(crate) struct BandEnv<'a> {
    pub report: &'a Report,
    pub rows: &'a RowSet,
    pub current: Option<usize>,
    pub summary: &'a [usize],
    /// Every row of the report, in its order (what `"report"` running totals run over).
    pub order: &'a [usize],
    /// The page number and page count (`PAGENUMBER()`, `TOTALPAGES()`), when known.
    pub pages: (Option<usize>, Option<usize>),
    pub params: &'a Params,
    pub now: Option<NaiveDateTime>,
    pub memo: &'a Memo,
    pub locale: reportcraft_expr::Locale,
}

impl BandEnv<'_> {
    /// A running total over the report's rows in order, starting again where the `reset`
    /// column's value changes (never without one), at the `current` row.
    fn report_running(&self, c: usize, func: reportcraft_expr::Func, reset: Option<usize>, current: usize) -> std::result::Result<Val, ExprError> {
        let mut cache = self.memo.report_running.try_borrow_mut().map_err(|_| ExprError::Value)?;
        let order = (self.order.as_ptr() as usize, self.order.len());
        if cache.order != order || cache.positions.is_empty() {
            *cache = ReportRunning { order, positions: self.order.iter().enumerate().map(|(i, &r)| (r, i)).collect(), values: HashMap::new() };
        }
        let Some(&at) = cache.positions.get(&current) else { return Ok(Val::Blank) };
        let row = |r: usize| self.rows.rows.get(r).map_or(&[][..], Vec::as_slice);
        let values = cache.values.entry((c, func, reset)).or_insert_with(|| {
            let mut out = Vec::with_capacity(self.order.len());
            let mut start = 0;
            while start < self.order.len() {
                // The run of rows with the same reset value (all of them without one).
                let first = self.order.get(start).map(|&r| reset.map(|k| self.rows.value(row(r), k)));
                let len = self.order.iter().skip(start).take_while(|&&r| reset.map(|k| self.rows.value(row(r), k)) == first.flatten()).count().max(1);
                let column: Vec<Val> = self.order.iter().skip(start).take(len).map(|&r| from_value(self.rows.value(row(r), c))).collect();
                out.extend(reportcraft_expr::running_values(func, &column));
                start += len;
            }
            out
        });
        Ok(values.get(at).cloned().unwrap_or(Val::Blank))
    }
}

impl Env for BandEnv<'_> {
    fn field(&self, name: &str) -> Val {
        match (resolve(self.rows, name), self.current) {
            (None, _) => Val::Error(ExprError::Name),
            (Some(_), None) => Val::Blank,
            (Some(c), Some(r)) => from_value(self.rows.value(self.rows.rows.get(r).map_or(&[], Vec::as_slice), c)),
        }
    }

    fn range(&self, name: &str) -> std::result::Result<Vec<Val>, ExprError> {
        let c = resolve(self.rows, name).ok_or(ExprError::Name)?;
        Ok(self.summary.iter().map(|&r| from_value(self.rows.value(self.rows.rows.get(r).map_or(&[], Vec::as_slice), c))).collect())
    }

    fn param(&self, name: &str) -> Val {
        param(self.report, self.params, name)
    }

    fn now(&self) -> Option<NaiveDateTime> {
        self.now
    }

    fn locale(&self) -> reportcraft_expr::Locale {
        self.locale
    }

    fn page_number(&self) -> Option<usize> {
        self.pages.0
    }

    fn total_pages(&self) -> Option<usize> {
        self.pages.1
    }

    fn running(&self, name: &str, func: reportcraft_expr::Func, over: RunningScope<'_>) -> std::result::Result<Val, ExprError> {
        let c = resolve(self.rows, name).ok_or(ExprError::Name)?;
        let Some(current) = self.current else { return Ok(Val::Blank) };
        let reset = match over {
            RunningScope::Band => None,
            RunningScope::Report => Some(None),
            RunningScope::Reset(field) => Some(Some(resolve(self.rows, field).ok_or(ExprError::Name)?)),
        };
        if let Some(reset) = reset {
            return self.report_running(c, func, reset, current);
        }
        let scope = (self.summary.as_ptr() as usize, self.summary.len());
        let mut cache = self.memo.running.try_borrow_mut().map_err(|_| ExprError::Value)?;
        if cache.scope != scope || cache.positions.is_empty() {
            *cache = Running { scope, positions: self.summary.iter().enumerate().map(|(i, &r)| (r, i)).collect(), values: HashMap::new() };
        }
        // A row the band doesn't summarise (a page footer's) has no running total.
        let Some(&at) = cache.positions.get(&current) else { return Ok(Val::Blank) };
        let values = cache.values.entry((c, func)).or_insert_with(|| {
            let column: Vec<Val> =
                self.summary.iter().map(|&r| from_value(self.rows.value(self.rows.rows.get(r).map_or(&[], Vec::as_slice), c))).collect();
            reportcraft_expr::running_values(func, &column)
        });
        Ok(values.get(at).cloned().unwrap_or(Val::Blank))
    }

    fn memo(&self, key: usize, compute: &mut dyn FnMut() -> Val) -> Val {
        let scope = (self.summary.as_ptr() as usize, self.summary.len());
        if let Ok(mut m) = self.memo.scope.try_borrow_mut() {
            if (m.0, m.1) != scope {
                *m = (scope.0, scope.1, HashMap::new());
            }
            if let Some(v) = m.2.get(&key) {
                return v.clone();
            }
        }
        let v = compute();
        if let Ok(mut m) = self.memo.scope.try_borrow_mut()
            && (m.0, m.1) == scope
        {
            m.2.insert(key, v.clone());
        }
        v
    }
}
