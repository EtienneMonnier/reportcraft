//! Writes a value with an element's format and the report's locale.

use chrono::format::{Item, StrftimeItems};
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use reportcraft_core::Value;
use reportcraft_model::{DateNumber, Format, LocaleStyle, MAX_DECIMALS, TextCase};

/// The text shown for `value`. Without a format, or when the format doesn't apply to the value,
/// the value is written as it is.
pub fn write(value: &Value, format: Option<&Format>, locale: &LocaleStyle) -> String {
    let Some(format) = format else { return value.to_string() };
    if value.is_null() {
        return String::new();
    }
    match format {
        Format::Number { decimals, grouping } => match value.as_f64() {
            Some(n) => number(n, *decimals, *grouping, locale),
            None => value.to_string(),
        },
        Format::Currency { symbol, decimals, symbol_after } => match value.as_f64() {
            Some(n) => currency(n, symbol, *decimals, *symbol_after, locale),
            None => value.to_string(),
        },
        Format::Percent { decimals } => match value.as_f64().map(|n| n * 100.0).filter(|n| n.is_finite()) {
            Some(n) => format!("{}{}%", number(n, *decimals, true, locale), locale.unit_space),
            None => value.to_string(),
        },
        Format::Date { pattern, from } => match from.and_then(|kind| stored_date(value, kind)).map(Value::Text).as_ref().unwrap_or(value) {
            Value::Text(t) => {
                let pattern = pattern.as_deref().unwrap_or(locale.date_pattern);
                // A date range parameter (`from..to`) writes both ends.
                let range =
                    t.split_once("..").and_then(|(a, b)| Some(format!("{} – {}", date(a, pattern, locale.names)?, date(b, pattern, locale.names)?)));
                range.or_else(|| date(t, pattern, locale.names)).unwrap_or_else(|| t.clone())
            }
            other => other.to_string(),
        },
        Format::Boolean { true_text, false_text } => match truth(value) {
            Some(true) => true_text.clone().unwrap_or_else(|| locale.yes.to_owned()),
            Some(false) => false_text.clone().unwrap_or_else(|| locale.no.to_owned()),
            None => value.to_string(),
        },
        Format::Text { case, prefix, suffix } => {
            let text = value.to_string();
            if text.trim().is_empty() {
                return String::new();
            }
            let text = match case {
                None => text,
                Some(TextCase::Upper) => text.to_uppercase(),
                Some(TextCase::Lower) => text.to_lowercase(),
                Some(TextCase::Title) => title_case(&text),
            };
            format!("{prefix}{text}{suffix}")
        }
    }
}

/// A date stored as a number (`kind` says how it counts) as ISO text (`2026-12-05`, or with the
/// time when it has one), in UTC; `None` for a value that isn't a number or a date out of range.
pub fn stored_date(value: &Value, kind: DateNumber) -> Option<String> {
    let n = value.as_f64().filter(|n| n.is_finite())?;
    if matches!(value, Value::Text(_)) {
        return None;
    }
    let at = match kind {
        DateNumber::Unix => DateTime::from_timestamp_millis((n * 1000.0).round() as i64)?.naive_utc(),
        DateNumber::UnixMs => DateTime::from_timestamp_millis(n.round() as i64)?.naive_utc(),
        DateNumber::Excel => {
            // Day 60 is Excel's 29 February 1900, a day that never was: before it, days count
            // from 1899-12-31.
            let base = if n < 61.0 { NaiveDate::from_ymd_opt(1899, 12, 31)? } else { NaiveDate::from_ymd_opt(1899, 12, 30)? };
            let millis = (n * 86_400_000.0).round() as i64;
            base.and_hms_opt(0, 0, 0)?.checked_add_signed(chrono::TimeDelta::try_milliseconds(millis)?)?
        }
    };
    Some(if at.time() == chrono::NaiveTime::MIN { at.date().to_string() } else { at.format("%Y-%m-%d %H:%M:%S").to_string() })
}

/// A value read as true or false: a boolean, 1 or 0, or the text `true`/`false` (any case).
pub(crate) fn truth(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::Int(1) => Some(true),
        Value::Int(0) => Some(false),
        Value::Number(n) if *n == 1.0 => Some(true),
        Value::Number(n) if *n == 0.0 => Some(false),
        Value::Text(t) if t.trim().eq_ignore_ascii_case("true") => Some(true),
        Value::Text(t) if t.trim().eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

/// Each word's first letter in capitals and the others small: a letter after a letter is small
/// (`jean-luc o'neil` → `Jean-Luc O'Neil`), as the `PROPER` formula writes it.
fn title_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut after_letter = false;
    for c in text.chars() {
        if after_letter {
            out.extend(c.to_lowercase());
        } else {
            out.extend(c.to_uppercase());
        }
        after_letter = c.is_alphabetic();
    }
    out
}

/// A step of a chart's value scale with `decimals` (the step's own, not the format's): in the
/// number, currency or percent format of the chart's values, else as a grouped number.
pub(crate) fn scale(n: f64, decimals: u8, format: Option<&Format>, locale: &LocaleStyle) -> String {
    match format {
        Some(Format::Number { grouping, .. }) => number(n, decimals, *grouping, locale),
        Some(Format::Currency { symbol, symbol_after, .. }) => currency(n, symbol, decimals, *symbol_after, locale),
        Some(Format::Percent { .. }) => {
            format!("{}{}%", number(n * 100.0, decimals.saturating_sub(2), true, locale), locale.unit_space)
        }
        _ => number(n, decimals, true, locale),
    }
}

/// `n` rounded to `decimals`, with the locale's separators. Never writes `-0`.
/// `n`'s size written with `decimals` decimals as spreadsheets round it: half away from zero,
/// on its first 15 significant digits (a whole number exactly). `format!` rounds the binary
/// value half to even instead: 2.5 → "2" (not "3"), 6.25 → "6.2", 2.675 → "2.67" (stored as
/// 2.67499…), an average of 1 and 1.01 → "1.00" (computed as 1.00499…).
pub(crate) fn rounded(n: f64, decimals: usize) -> String {
    let size = n.abs();
    if !size.is_finite() || size.fract() == 0.0 {
        return format!("{size:.decimals$}");
    }
    // Its first 15 significant digits, and the power of ten of the first: "6.25000000000000e0".
    let sci = format!("{size:.14e}");
    let (mantissa, power) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).map(|b| b - b'0').collect();
    let power: i64 = power.parse().unwrap_or(0);
    // The digits up to the last decimal: under a tenth of the last decimal, nothing is left.
    let Ok(keep) = usize::try_from(power.saturating_add(1).saturating_add(i64::try_from(decimals).unwrap_or(0))) else {
        return format!("{:.decimals$}", 0.0);
    };
    let mut kept: Vec<u8> = (0..keep).map(|i| digits.get(i).copied().unwrap_or(0)).collect();
    if digits.get(keep).is_some_and(|d| *d >= 5) {
        // Half or more of the last decimal: one more, carried left (9.995 → 10.00).
        let carried = kept.iter_mut().rev().all(|d| {
            *d = (*d + 1) % 10;
            *d == 0
        });
        if carried {
            kept.insert(0, 1);
        }
    }
    let mut written: String = kept.iter().map(|d| char::from(b'0' + d)).collect();
    while written.len() <= decimals {
        written.insert(0, '0');
    }
    match written.split_at_checked(written.len() - decimals) {
        Some((int, frac)) if decimals > 0 => format!("{int}.{frac}"),
        _ => written,
    }
}

fn number(n: f64, decimals: u8, grouping: bool, locale: &LocaleStyle) -> String {
    let decimals = usize::from(decimals.min(MAX_DECIMALS));
    let fixed = rounded(n, decimals);
    let negative = n < 0.0 && fixed.chars().any(|c| c.is_ascii_digit() && c != '0');
    let (int_part, frac_part) = fixed.split_once('.').unwrap_or((fixed.as_str(), ""));
    let mut out = String::with_capacity(fixed.len() + fixed.len() / 3 + 1);
    if negative {
        out.push('-');
    }
    let digits = int_part.len();
    for (i, c) in int_part.chars().enumerate() {
        if grouping && i > 0 && (digits - i) % 3 == 0 {
            out.push(locale.group);
        }
        out.push(c);
    }
    if !frac_part.is_empty() {
        out.push(locale.decimal);
        out.push_str(frac_part);
    }
    out
}

fn currency(n: f64, symbol: &str, decimals: u8, symbol_after: bool, locale: &LocaleStyle) -> String {
    let amount = number(n.abs(), decimals, true, locale);
    let negative = n < 0.0 && amount.chars().any(|c| c.is_ascii_digit() && c != '0');
    let sign = if negative { "-" } else { "" };
    if symbol_after {
        let space = if locale.unit_space.is_empty() { "\u{a0}" } else { locale.unit_space };
        format!("{sign}{amount}{space}{symbol}")
    } else {
        format!("{sign}{symbol}{amount}")
    }
}

/// A date or date-time written as text by a data source (ISO 8601, SQL, RFC 3339), rewritten
/// with `pattern`, day and month names in `names`' language. `None` when the text isn't a date
/// or the pattern isn't valid.
fn date(text: &str, pattern: &str, names: chrono::Locale) -> Option<String> {
    let items: Vec<Item<'_>> = StrftimeItems::new(pattern).collect();
    if items.iter().any(|i| matches!(i, Item::Error)) {
        return None;
    }
    let parsed = parse_date(text)?;
    let mut out = String::new();
    // The time is the one written in the data: it is formatted as is, not converted.
    std::fmt::Write::write_fmt(&mut out, format_args!("{}", parsed.and_utc().format_localized_with_items(items.into_iter(), names))).ok()?;
    Some(out)
}

/// Text read as a date-time as the data writes them: ISO dates (`2026-10-31`), date-times with
/// or without seconds and an offset (the local time is kept), RFC 3339.
pub(crate) fn parse_date(text: &str) -> Option<NaiveDateTime> {
    let t = text.trim();
    DateTime::parse_from_rfc3339(t)
        .map(|d| d.naive_local())
        .ok()
        .or_else(|| {
            ["%Y-%m-%d %H:%M:%S%.f%#z", "%Y-%m-%d %H:%M:%S%#z"].iter().find_map(|f| DateTime::parse_from_str(t, f).ok().map(|d| d.naive_local()))
        })
        .or_else(|| ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M"].iter().find_map(|f| NaiveDateTime::parse_from_str(t, f).ok()))
        .or_else(|| NaiveDate::parse_from_str(t, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)))
}

/// `when` written with `pattern`, day and month names in `names`' language.
pub(crate) fn localized(when: NaiveDate, pattern: &str, names: chrono::Locale) -> String {
    let items: Vec<Item<'_>> = StrftimeItems::new(pattern).collect();
    if items.iter().any(|i| matches!(i, Item::Error)) {
        return when.to_string();
    }
    let mut out = String::new();
    let shown = when.and_time(chrono::NaiveTime::MIN).and_utc();
    match std::fmt::Write::write_fmt(&mut out, format_args!("{}", shown.format_localized_with_items(items.into_iter(), names))) {
        Ok(()) => out,
        Err(_) => when.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reportcraft_model::locale_or_default;

    fn num(n: f64, d: u8, tag: &str) -> String {
        write(&Value::Number(n), Some(&Format::Number { decimals: d, grouping: true }), &locale_or_default(tag))
    }

    #[test]
    fn numbers_follow_the_locale() {
        assert_eq!(num(1234567.891, 2, "en"), "1,234,567.89");
        assert_eq!(num(1234567.891, 2, "fr"), "1\u{202f}234\u{202f}567,89");
        assert_eq!(num(1234567.891, 0, "de"), "1.234.568");
        assert_eq!(num(-1234.5, 1, "de-CH"), "-1\u{2019}234.5");
        assert_eq!(num(999.0, 0, "en"), "999");
        assert_eq!(num(-0.001, 2, "en"), "0.00", "no negative zero");
        assert_eq!(write(&Value::Int(1000), Some(&Format::Number { decimals: 0, grouping: false }), &locale_or_default("en")), "1000");
        assert_eq!(num(1e300, 0, "en").len(), 401, "huge numbers are written in full, not panicking");
    }

    #[test]
    fn numbers_round_half_away_from_zero_on_15_significant_digits_as_spreadsheets_do() {
        let cases = [
            (2.5, 0, "3"),
            (0.5, 0, "1"),
            (1.5, 0, "2"),
            (-2.5, 0, "-3"),
            (1234.5, 0, "1,235"),
            (6.25, 1, "6.3"),
            (7.25, 1, "7.3"),
            (0.125, 2, "0.13"),
            // Stored or computed just under half: rounded on 15 digits, as a spreadsheet shows it.
            (2.675, 2, "2.68"),
            (1.005, 2, "1.01"),
            ((1.0 + 1.01) / 2.0, 2, "1.01"),
            (0.1 + 0.2, 2, "0.30"),
            // Carried to the left, or nothing left.
            (9.995, 2, "10.00"),
            (99.5, 0, "100"),
            (0.005, 2, "0.01"),
            (0.004, 2, "0.00"),
            (1e-300, 2, "0.00"),
            (-0.004, 2, "0.00"),
            // Below half, and whole numbers, as they were.
            (2.4999, 0, "2"),
            (1234567.891, 2, "1,234,567.89"),
            (1_234_567_890_123_456.0, 0, "1,234,567,890,123,456"),
            (0.1, 10, "0.1000000000"),
        ];
        for (n, d, out) in cases {
            assert_eq!(num(n, d, "en"), out, "{n} to {d} decimals");
        }
        assert_eq!(num(6.25, 1, "fr"), "6,3");
        assert_eq!(rounded(f64::NAN, 2), "NaN");
        let eur = Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true };
        assert_eq!(write(&Value::Number(0.125), Some(&eur), &locale_or_default("fr")), "0,13\u{a0}€");
        let pct = Format::Percent { decimals: 0 };
        assert_eq!(write(&Value::Number(0.125), Some(&pct), &locale_or_default("en")), "13%");
    }

    #[test]
    fn currencies_and_percentages() {
        let eur = Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true };
        let usd = Format::Currency { symbol: "$".into(), decimals: 2, symbol_after: false };
        assert_eq!(write(&Value::Number(1260.5), Some(&eur), &locale_or_default("fr")), "1\u{202f}260,50\u{a0}€");
        assert_eq!(write(&Value::Number(-5.0), Some(&usd), &locale_or_default("en-US")), "-$5.00");
        assert_eq!(write(&Value::Text("12.5".into()), Some(&usd), &locale_or_default("en")), "$12.50", "numeric text");
        let pct = Format::Percent { decimals: 1 };
        assert_eq!(write(&Value::Number(0.125), Some(&pct), &locale_or_default("en")), "12.5%");
        assert_eq!(write(&Value::Number(0.125), Some(&pct), &locale_or_default("fr")), "12,5\u{a0}%");
    }

    #[test]
    fn dates_from_iso_sql_and_rfc3339() {
        let d = |text: &str, pattern: Option<&str>, tag: &str| {
            write(&Value::Text(text.into()), Some(&Format::Date { pattern: pattern.map(str::to_owned), from: None }), &locale_or_default(tag))
        };
        assert_eq!(d("2026-10-01", None, "fr"), "01/10/2026");
        assert_eq!(d("2026-10-01", None, "en-US"), "10/01/2026");
        assert_eq!(d("2026-10-01 14:05:00", Some("%d.%m.%Y %H:%M"), "de"), "01.10.2026 14:05");
        assert_eq!(d("2026-10-01 14:05:00.123+02", Some("%H:%M"), "en"), "14:05");
        assert_eq!(d("2026-10-01T14:05:00Z", None, "en"), "2026-10-01");
        assert_eq!(d("not a date", None, "en"), "not a date");
        assert_eq!(d("2026-10-01..2026-10-31", None, "fr"), "01/10/2026 – 31/10/2026");
        assert_eq!(d("2026-10-01", Some("%Q"), "en"), "2026-10-01", "a bad pattern leaves the text");
    }

    #[test]
    fn day_and_month_names_follow_the_report_language() {
        let d = |pattern: &str, tag: &str| {
            write(
                &Value::Text("2026-11-11 15:30:00".into()),
                Some(&Format::Date { pattern: Some(pattern.into()), from: None }),
                &locale_or_default(tag),
            )
        };
        let long = "%A %-d %B %Y";
        assert_eq!(d(long, "en"), "Wednesday 11 November 2026");
        assert_eq!(d(long, "fr"), "mercredi 11 novembre 2026");
        assert_eq!(d(long, "fr-CH"), "mercredi 11 novembre 2026");
        assert_eq!(d(long, "de"), "Mittwoch 11 November 2026");
        assert_eq!(d(long, "es"), "miércoles 11 noviembre 2026");
        assert_eq!(d(long, "it"), "mercoledì 11 novembre 2026");
        assert_eq!(d(long, "nl"), "woensdag 11 november 2026");
        assert_eq!(d(long, "pt"), "quarta 11 novembro 2026");
        assert_eq!(d("%a %b", "de"), "Mi Nov");
        assert_eq!(d("%B", "xx-YY"), "November", "an unknown locale writes English");
        assert_eq!(d("%I:%M %p", "en-US"), "03:30 PM");
    }

    #[test]
    fn dates_stored_as_numbers_are_read_as_they_count() {
        let date = |from, pattern: &str| Format::Date { pattern: Some(pattern.into()), from: Some(from) };
        let w = |v: Value, f: &Format| write(&v, Some(f), &locale_or_default("fr"));
        // 2026-12-05 14:30 UTC, counted three ways.
        assert_eq!(w(Value::Int(1_796_481_000), &date(DateNumber::Unix, "%d/%m/%Y %H:%M")), "05/12/2026 14:30");
        assert_eq!(w(Value::Number(1_796_481_000_000.0), &date(DateNumber::UnixMs, "%d/%m/%Y %H:%M")), "05/12/2026 14:30");
        assert_eq!(w(Value::Number(46361.0 + 14.5 / 24.0), &date(DateNumber::Excel, "%d/%m/%Y %H:%M")), "05/12/2026 14:30");
        assert_eq!(w(Value::Int(46361), &date(DateNumber::Excel, "%A %-d %B %Y")), "samedi 5 décembre 2026");
        // Excel's 1900 calendar: day 1 is 1 January 1900, day 59 the 28th of February.
        assert_eq!(stored_date(&Value::Int(1), DateNumber::Excel).as_deref(), Some("1900-01-01"));
        assert_eq!(stored_date(&Value::Int(59), DateNumber::Excel).as_deref(), Some("1900-02-28"));
        assert_eq!(stored_date(&Value::Int(46361), DateNumber::Excel).as_deref(), Some("2026-12-05"), "no time: the date alone");
        // Text dates still read as dates; text and out-of-range numbers stay as they are.
        assert_eq!(w(Value::Text("2026-12-05".into()), &date(DateNumber::Unix, "%d/%m/%Y")), "05/12/2026");
        assert_eq!(w(Value::Text("1796481000".into()), &date(DateNumber::Unix, "%d/%m/%Y")), "1796481000");
        assert_eq!(w(Value::Number(1e300), &date(DateNumber::Unix, "%d/%m/%Y")), Value::Number(1e300).to_string());
        assert_eq!(stored_date(&Value::Number(-1e300), DateNumber::Excel), None);
        // Without `from`, a number is a number.
        assert_eq!(write(&Value::Int(46361), Some(&Format::Date { pattern: None, from: None }), &locale_or_default("en")), "46361");
    }

    #[test]
    fn yes_or_no_in_the_report_language_or_the_texts_given() {
        let yes_no = Format::Boolean { true_text: None, false_text: None };
        let w = |v: Value, f: &Format, tag: &str| write(&v, Some(f), &locale_or_default(tag));
        assert_eq!(w(Value::Bool(true), &yes_no, "en"), "Yes");
        assert_eq!(w(Value::Bool(false), &yes_no, "fr"), "Non");
        assert_eq!(w(Value::Int(1), &yes_no, "de-CH"), "Ja");
        assert_eq!(w(Value::Number(0.0), &yes_no, "pt"), "Não");
        assert_eq!(w(Value::Text(" TRUE ".into()), &yes_no, "es"), "Sí");
        assert_eq!(w(Value::Int(2), &yes_no, "en"), "2", "neither true nor false");
        assert_eq!(w(Value::Text("maybe".into()), &yes_no, "en"), "maybe");
        assert_eq!(w(Value::Null, &yes_no, "en"), "");
        let ticks = Format::Boolean { true_text: Some("✓".into()), false_text: Some(String::new()) };
        assert_eq!(w(Value::Bool(true), &ticks, "fr"), "✓");
        assert_eq!(w(Value::Bool(false), &ticks, "fr"), "");
    }

    #[test]
    fn text_in_a_case_between_a_prefix_and_a_suffix() {
        let text = |case, prefix: &str, suffix: &str| Format::Text { case, prefix: prefix.into(), suffix: suffix.into() };
        let en = locale_or_default("en");
        assert_eq!(write(&Value::Text("lyon".into()), Some(&text(Some(TextCase::Upper), "", "")), &en), "LYON");
        assert_eq!(write(&Value::Text("ÉTÉ".into()), Some(&text(Some(TextCase::Lower), "", "")), &en), "été");
        assert_eq!(write(&Value::Text("jean-luc o'NEIL".into()), Some(&text(Some(TextCase::Title), "", "")), &en), "Jean-Luc O'Neil");
        assert_eq!(write(&Value::Int(1042), Some(&text(None, "Ref. ", "")), &en), "Ref. 1042");
        assert_eq!(write(&Value::Number(12.5), Some(&text(None, "", " kg")), &en), "12.5 kg");
        assert_eq!(write(&Value::Text("  ".into()), Some(&text(None, "Tel. ", "")), &en), "", "blank stays blank");
        assert_eq!(write(&Value::Null, Some(&text(None, "Tel. ", "")), &en), "");
    }

    #[test]
    fn values_the_format_does_not_fit_are_written_as_they_are() {
        let n = Format::Number { decimals: 2, grouping: true };
        let en = locale_or_default("en");
        assert_eq!(write(&Value::Text("n/a".into()), Some(&n), &en), "n/a");
        assert_eq!(write(&Value::Null, Some(&n), &en), "");
        assert_eq!(write(&Value::Int(3), Some(&Format::Date { pattern: None, from: None }), &en), "3");
        assert_eq!(write(&Value::Number(2.5), None, &en), "2.5");
    }
}
