//! A KPI tile's trend: its totals per period of a date field, how the last changed from the one
//! before, and a sparkline of them.

use std::collections::BTreeMap;

use chrono::{Datelike, Days, Months, NaiveDate};
use reportcraft_core::{RowSet, Value};
use reportcraft_model::{AggregateFn, Color, Content, Element, Format, LocaleStyle, Period};

use crate::{Item, Shape, aggregate, format, row_of};

/// The most periods a trend totals: the latest ones.
pub(crate) const MAX_PERIODS: usize = 120;
/// The sparkline's colour (the charts' first).
pub(crate) const SPARK: &str = "#3b6ea8";
/// The sparkline's stroke and its last point's radius.
const SPARK_LINE_MM: f64 = 0.35;
const DOT_MM: f64 = 0.7;

/// The first day of the period `day` falls in (weeks from Monday).
pub(crate) fn start(day: NaiveDate, period: Period) -> Option<NaiveDate> {
    match period {
        Period::Day => Some(day),
        Period::Week => day.checked_sub_days(Days::new(u64::from(day.weekday().num_days_from_monday()))),
        Period::Month => day.with_day(1),
        Period::Quarter => NaiveDate::from_ymd_opt(day.year(), day.month0() / 3 * 3 + 1, 1),
        Period::Year => NaiveDate::from_ymd_opt(day.year(), 1, 1),
    }
}

/// The start of the period before the one starting on `start`.
pub(crate) fn before(start: NaiveDate, period: Period) -> Option<NaiveDate> {
    match period {
        Period::Day => start.checked_sub_days(Days::new(1)),
        Period::Week => start.checked_sub_days(Days::new(7)),
        Period::Month => start.checked_sub_months(Months::new(1)),
        Period::Quarter => start.checked_sub_months(Months::new(3)),
        Period::Year => start.checked_sub_months(Months::new(12)),
    }
}

/// How the period starting on `start` is named in the report's language: its date,
/// `W48 2026`, `Nov 2026`, `Q4 2026`, `2026`.
pub(crate) fn name(start: NaiveDate, period: Period, locale: &LocaleStyle) -> String {
    match period {
        Period::Day => format::localized(start, locale.date_pattern, locale.names),
        Period::Week => {
            let week = start.iso_week();
            format!("{}{} {}", locale.week, week.week(), week.year())
        }
        Period::Month => format::localized(start, "%b %Y", locale.names),
        Period::Quarter => format!("{}{} {}", locale.quarter, start.month0() / 3 + 1, start.year()),
        Period::Year => start.year().to_string(),
    }
}

/// A tile's totals per period of its trend's date field: each period's start and total, oldest
/// first, every period from the first with a dated row to the last (at most `MAX_PERIODS`, the
/// latest). A period without rows totals 0 when counting or summing, and nothing otherwise.
/// Empty without a trend, its fields, or a row whose date reads.
pub(crate) fn totals(el: &Element, rows: &RowSet, summary: &[usize]) -> Vec<(NaiveDate, Option<f64>)> {
    let Content::Kpi { value, function, trend: Some(trend), .. } = &el.content else { return Vec::new() };
    let (Some(d), Some(v)) = (rows.column_index(&trend.date), rows.column_index(value)) else { return Vec::new() };
    let mut by: BTreeMap<NaiveDate, Vec<usize>> = BTreeMap::new();
    for &r in summary {
        let Value::Text(t) = rows.value(row_of(rows, r), d) else { continue };
        if let Some(s) = format::parse_date(t).and_then(|at| start(at.date(), trend.period)) {
            by.entry(s).or_default().push(r);
        }
    }
    let (Some(first), Some(last)) = (by.keys().next().copied(), by.keys().next_back().copied()) else { return Vec::new() };
    let mut starts = vec![last];
    while starts.len() < MAX_PERIODS {
        match starts.last().and_then(|s| before(*s, trend.period)).filter(|s| *s >= first) {
            Some(s) => starts.push(s),
            None => break,
        }
    }
    starts.reverse();
    let empty = matches!(function, AggregateFn::Count | AggregateFn::Sum).then_some(0.0);
    let total = |members: &Vec<usize>| aggregate(*function, members.iter().map(|&r| rows.value(row_of(rows, r), v))).as_f64();
    starts.into_iter().map(|s| (s, by.get(&s).map_or(empty, total))).collect()
}

/// How the last period's total changed from the one before's, in percent of it; `None` when
/// either has no total or the one before is 0.
pub(crate) fn change(totals: &[(NaiveDate, Option<f64>)]) -> Option<(f64, NaiveDate)> {
    let [.., (before, Some(was)), (_, Some(now))] = totals else { return None };
    (*was != 0.0).then(|| ((now - was) / was.abs() * 100.0, *before)).filter(|(p, _)| p.is_finite())
}

/// The change written as the tile shows it: its size in percent (one decimal under 10 %), the
/// word for "compared with" and the period it is compared with (`8.2 % vs Nov 2026`).
pub(crate) fn change_text(percent: f64, (before, period): (NaiveDate, Period), locale: &LocaleStyle) -> String {
    let size = percent.abs();
    let decimals = if size < 10.0 && size.fract() != 0.0 { 1 } else { 0 };
    let shown = format::write(&Value::Number(size), Some(&Format::Number { decimals, grouping: true }), locale);
    format!("{shown}{}% {} {}", locale.unit_space, locale.versus, name(before, period, locale))
}

/// A triangle pointing up (the total grew) or down, `size` wide, its box's corner at (`x`, `y`).
pub(crate) fn arrow((x, y): (f64, f64), size: f64, up: bool, colour: Color) -> Item {
    let points =
        if up { vec![[x, y + size], [x + size, y + size], [x + size / 2.0, y]] } else { vec![[x, y], [x + size, y], [x + size / 2.0, y + size]] };
    shape((x, y, size, size), Shape::Polygon { points, fill: format!("#{}", colour.hex()) })
}

/// The totals as a line across `(x, y, w, h)`, lowest at the bottom and highest at the top,
/// broken where a period has no total; its last point marked in `last` colour.
pub(crate) fn sparkline(totals: &[(NaiveDate, Option<f64>)], (x, y, w, h): (f64, f64, f64, f64), last: &str) -> Vec<Item> {
    let values: Vec<f64> = totals.iter().filter_map(|t| t.1).collect();
    let (lo, hi) = values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    if values.is_empty() || w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let n = totals.len().saturating_sub(1).max(1) as f64;
    let at = |k: usize, v: f64| {
        let up = if hi > lo { (v - lo) / (hi - lo) } else { 0.5 };
        (x + k as f64 / n * w, y + h - up * h)
    };
    let mut items = Vec::new();
    for (k, pair) in totals.windows(2).enumerate() {
        if let [(_, Some(a)), (_, Some(b))] = pair {
            let ((x1, y1), (x2, y2)) = (at(k, *a), at(k + 1, *b));
            items.push(shape((x1, y1, x2 - x1, y2 - y1), Shape::Line { thickness_mm: SPARK_LINE_MM, color: SPARK.into() }));
        }
    }
    if let Some((k, Some(v))) = totals.iter().enumerate().rev().map(|(k, t)| (k, t.1)).find(|t| t.1.is_some()) {
        let (cx, cy) = at(k, v);
        let points = (0..12)
            .map(|i| {
                let a = f64::from(i) * std::f64::consts::TAU / 12.0;
                [cx + DOT_MM * a.cos(), cy + DOT_MM * a.sin()]
            })
            .collect();
        items.push(shape((cx - DOT_MM, cy - DOT_MM, 2.0 * DOT_MM, 2.0 * DOT_MM), Shape::Polygon { points, fill: last.to_owned() }));
    }
    items
}

fn shape((x, y, w, h): (f64, f64, f64, f64), shape: Shape) -> Item {
    Item {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        style: reportcraft_model::TextStyle::default(),
        text: String::new(),
        shape: Some(shape),
        cell: None,
        pick: None,
        chart: None,
        angle: None,
    }
}

#[cfg(test)]
mod tests {
    use super::{before, change, change_text, name, start};
    use chrono::NaiveDate;
    use reportcraft_model::{Period, locale_or_default};

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn periods_start_step_back_and_are_named_in_the_reports_language() {
        let (en, fr) = (locale_or_default("en"), locale_or_default("fr"));
        // Thursday 2026-11-26: its week from Monday the 23rd (ISO week 48), November, Q4, 2026.
        let at = day(2026, 11, 26);
        let cases = [
            (Period::Day, day(2026, 11, 26), day(2026, 11, 25), "2026-11-26", "26/11/2026"),
            (Period::Week, day(2026, 11, 23), day(2026, 11, 16), "W48 2026", "S48 2026"),
            (Period::Month, day(2026, 11, 1), day(2026, 10, 1), "Nov 2026", "nov. 2026"),
            (Period::Quarter, day(2026, 10, 1), day(2026, 7, 1), "Q4 2026", "T4 2026"),
            (Period::Year, day(2026, 1, 1), day(2025, 1, 1), "2026", "2026"),
        ];
        for (period, first, previous, english, french) in cases {
            assert_eq!(start(at, period), Some(first), "{period:?}");
            assert_eq!(before(first, period), Some(previous), "{period:?}");
            assert_eq!((name(first, period, &en), name(first, period, &fr)), (english.to_owned(), french.to_owned()));
        }
        // Weeks across the new year are named by their ISO year; March 31st steps back to February.
        assert_eq!(name(day(2026, 12, 28), Period::Week, &en), "W53 2026");
        assert_eq!(start(day(2027, 1, 1), Period::Week), Some(day(2026, 12, 28)));
        assert_eq!(before(day(2026, 3, 1), Period::Month), Some(day(2026, 2, 1)));
        assert_eq!(start(NaiveDate::MIN, Period::Week), None);
    }

    #[test]
    fn a_change_is_a_share_of_the_period_before_written_with_its_name() {
        let en = locale_or_default("en");
        let months = |a: Option<f64>, b: Option<f64>| [(day(2026, 10, 1), a), (day(2026, 11, 1), b)];
        assert_eq!(change(&months(Some(80.0), Some(100.0))), Some((25.0, day(2026, 10, 1))));
        // Against a negative total, a rise is still a rise.
        assert_eq!(change(&months(Some(-50.0), Some(-25.0))).map(|c| c.0), Some(50.0));
        assert_eq!(change(&months(Some(0.0), Some(100.0))), None);
        assert_eq!(change(&months(None, Some(100.0))), None);
        assert_eq!(change(&[(day(2026, 11, 1), Some(100.0))]), None);
        // One decimal under 10 %, none above; the size only, the arrow tells the way.
        assert_eq!(change_text(-8.26, (day(2026, 10, 1), Period::Month), &en), "8.3% vs Oct 2026");
        assert_eq!(change_text(41.4, (day(2026, 10, 1), Period::Month), &en), "41% vs Oct 2026");
        assert_eq!(change_text(41.4, (day(2026, 10, 1), Period::Month), &locale_or_default("fr")), "41\u{a0}% vs oct. 2026");
    }
}
