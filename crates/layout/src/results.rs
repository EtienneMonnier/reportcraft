//! Totals subreports hand their parent (`SubreportResult`): computed before the layout as fields
//! of the parent's rows, so the parent's formulas, totals, groups and conditions read them like
//! the data's own.

use std::collections::HashMap;

use reportcraft_core::{Cancel, Column, Error, FieldType, Result, RowSet, Value};
use reportcraft_model::{AggregateFn, Content, Report, SubreportLink, SubreportResult};

use crate::{Datasets, Params, aggregate, formula, link_key, row_of};

/// `rows` with the report's subreport results, then its named formulas, as extra columns; `None`
/// when it has neither.
pub(crate) fn prepared(report: &Report, rows: &RowSet, datasets: &Datasets, params: &Params, cancel: &Cancel) -> Result<Option<RowSet>> {
    let with_results = with_results(report, rows, datasets, params, cancel)?;
    let base = with_results.as_ref().unwrap_or(rows);
    Ok(formula::with_formulas(report, base, params, cancel)?.or(with_results))
}

/// `rows` with a column per subreport result; `None` when the report's subreports hand back none.
fn with_results(report: &Report, rows: &RowSet, datasets: &Datasets, params: &Params, cancel: &Cancel) -> Result<Option<RowSet>> {
    let subreports: Vec<(&Report, &str, &[SubreportLink], &[SubreportResult])> = report
        .bands()
        .into_iter()
        .flat_map(|(_, b)| &b.elements)
        .filter_map(|el| match &el.content {
            Content::Subreport { report, dataset, links, results, .. } if !results.is_empty() => {
                Some((report.as_ref(), dataset.as_str(), links.as_slice(), results.as_slice()))
            }
            _ => None,
        })
        .collect();
    if subreports.is_empty() {
        return Ok(None);
    }
    let mut out = rows.clone();
    for (child, dataset, links, results) in subreports {
        let columns = results_of(child, dataset, links, results, (&out, datasets), params, cancel)?;
        for (r, values) in results.iter().zip(columns) {
            out.columns.push(Column { name: r.name.clone(), field_type: FieldType::Number });
            for (row, v) in out.rows.iter_mut().zip(values) {
                // Rows shorter than the columns (ragged data) are padded first.
                row.resize(out.columns.len() - 1, Value::Null);
                row.push(v);
            }
        }
    }
    Ok(Some(out))
}

/// For each result, its value for each of `parent`'s rows.
fn results_of(
    child: &Report,
    dataset: &str,
    links: &[SubreportLink],
    results: &[SubreportResult],
    (parent, datasets): (&RowSet, &Datasets),
    params: &Params,
    cancel: &Cancel,
) -> Result<Vec<Vec<Value>>> {
    let data = datasets.get(dataset).ok_or_else(|| Error::NotFound(format!("subreport dataset `{dataset}` (load it first)")))?;
    let parent_cols = links
        .iter()
        .map(|l| parent.column_index(&l.parent).ok_or_else(|| Error::NotFound(format!("subreport link field `{}`", l.parent))))
        .collect::<Result<Vec<_>>>()?;
    let child_cols = links
        .iter()
        .map(|l| data.column_index(&l.child).ok_or_else(|| Error::NotFound(format!("subreport link field `{}` in `{dataset}`", l.child))))
        .collect::<Result<Vec<_>>>()?;
    // The dataset's rows by link key, as the subreport finds them; a missing value links to nothing.
    let mut index: HashMap<Vec<String>, Vec<usize>> = HashMap::new();
    for (i, r) in data.rows.iter().enumerate() {
        if !child_cols.iter().any(|&c| data.value(r, c).is_null()) {
            index.entry(child_cols.iter().map(|&c| link_key(data.value(r, c))).collect()).or_default().push(i);
        }
    }
    // A result of the subreport's own formulas (or of its own subreports) needs its rows computed
    // as the subreport computes them: over the rows it shows.
    let computed = results.iter().any(|r| data.column_index(&r.field).is_none());
    let all: Vec<usize> = (0..data.rows.len()).collect();
    let mut out = vec![Vec::with_capacity(parent.rows.len()); results.len()];
    for (n, row) in parent.rows.iter().enumerate() {
        if n % 1024 == 0 {
            cancel.check("the subreport results")?;
        }
        let linked: &[usize] = if links.is_empty() {
            &all
        } else if parent_cols.iter().any(|&c| parent.value(row, c).is_null()) {
            &[]
        } else {
            index.get(&parent_cols.iter().map(|&c| link_key(parent.value(row, c))).collect::<Vec<_>>()).map_or(&[], Vec::as_slice)
        };
        let shown;
        let (rows, ix): (&RowSet, Vec<usize>) = if computed {
            let set = RowSet { columns: data.columns.clone(), rows: linked.iter().map(|&i| row_of(data, i).to_vec()).collect() };
            shown = prepared(child, &set, datasets, params, cancel)?.unwrap_or(set);
            (&shown, (0..shown.rows.len()).collect())
        } else {
            (data.as_ref(), linked.to_vec())
        };
        for (r, column) in results.iter().zip(out.iter_mut()) {
            let c = rows.column_index(&r.field).ok_or_else(|| Error::NotFound(format!("subreport result field `{}` in `{dataset}`", r.field)))?;
            column.push(total(r.function, ix.iter().map(|&i| rows.value(row_of(rows, i), c))));
        }
    }
    Ok(out)
}

/// `aggregate`, with 0 for a sum or count over no rows: an invoice without payments has paid 0.
fn total<'v>(function: AggregateFn, values: impl Iterator<Item = &'v Value>) -> Value {
    match aggregate(function, values) {
        Value::Null if function == AggregateFn::Sum => Value::Int(0),
        v => v,
    }
}
