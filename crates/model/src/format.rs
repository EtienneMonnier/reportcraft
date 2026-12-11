//! How a field or total is written: numbers, currencies, percentages, dates, yes or no and text,
//! following the report's locale. Locales are a typed table (data over code); an unknown tag falls back to `en`.

use serde::{Deserialize, Serialize};

/// Most decimals a format may ask for.
pub const MAX_DECIMALS: u8 = 10;

/// A format for one element's value. Values the format doesn't apply to (text in a number
/// format, a number in a date format) are written as they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Format {
    /// `1,234.50`: fixed decimals, optional thousands grouping.
    Number {
        #[serde(default)]
        decimals: u8,
        #[serde(default = "yes")]
        grouping: bool,
    },
    /// `1,234.50 €` or `$1,234.50`.
    Currency {
        symbol: String,
        #[serde(default = "two")]
        decimals: u8,
        /// Symbol after the amount (with the locale's space), else before it.
        #[serde(default)]
        symbol_after: bool,
    },
    /// `12.5%`: the value times 100.
    Percent {
        #[serde(default)]
        decimals: u8,
    },
    /// A date or date-time, with a `strftime`-style pattern (`%d/%m/%Y`), or the locale's date.
    /// Dates come as ISO text; with `from`, a number is read as a date stored that way.
    Date {
        #[serde(default)]
        pattern: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<DateNumber>,
    },
    /// `Yes` or `No` in the report's language (`Oui`/`Non` in French), or the texts given, for a
    /// true or false value: a boolean, 1 or 0, `true` or `false`.
    Boolean {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        true_text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        false_text: Option<String>,
    },
    /// The value as text, in upper, lower or title case, after a prefix and before a suffix
    /// (`Ref. 1042`, `12 kg`); a blank value stays blank, without them.
    Text {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        case: Option<TextCase>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        prefix: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        suffix: String,
    },
}

/// How a date stored as a number counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateNumber {
    /// Seconds since 1970-01-01 00:00 UTC (Unix time).
    Unix,
    /// Milliseconds since 1970-01-01 00:00 UTC (JavaScript, Java).
    UnixMs,
    /// Days since 1899-12-30, the fraction being the time of day (Excel, LibreOffice, OLE dates).
    Excel,
}

/// The case a text format writes letters in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextCase {
    Upper,
    Lower,
    /// The first letter of each word in capitals, the others in small letters.
    Title,
}

/// Most characters in a format's own texts (a prefix, a suffix, a yes or no).
pub const MAX_FORMAT_TEXT: usize = 200;

fn yes() -> bool {
    true
}

fn two() -> u8 {
    2
}

impl Format {
    /// The decimals asked for, when the format has them.
    pub fn decimals(&self) -> Option<u8> {
        match self {
            Format::Number { decimals, .. } | Format::Currency { decimals, .. } | Format::Percent { decimals } => Some(*decimals),
            Format::Date { .. } | Format::Boolean { .. } | Format::Text { .. } => None,
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Format::Number { .. } | Format::Currency { .. } | Format::Percent { .. })
    }

    /// The texts the format writes itself, each at most `MAX_FORMAT_TEXT` characters.
    pub fn texts_are_valid(&self) -> bool {
        let short = |t: &str| t.chars().count() <= MAX_FORMAT_TEXT;
        match self {
            Format::Boolean { true_text, false_text } => [true_text, false_text].into_iter().flatten().all(|t| short(t)),
            Format::Text { prefix, suffix, .. } => short(prefix) && short(suffix),
            Format::Currency { symbol, .. } => short(symbol),
            _ => true,
        }
    }
}

/// A locale's conventions for writing numbers and dates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocaleStyle {
    pub tag: &'static str,
    pub decimal: char,
    pub group: char,
    /// Between a number and `%` or a trailing currency symbol (empty when none).
    pub unit_space: &'static str,
    pub date_pattern: &'static str,
    /// Day and month names (`%A`, `%B`, `%a`, `%b`) and AM/PM in this language.
    pub names: chrono::Locale,
    /// How a boolean format writes true and false.
    pub yes: &'static str,
    pub no: &'static str,
    /// The word before a KPI tile's target.
    pub target: &'static str,
    /// The name of a workbook's sheet holding its charts' totals.
    pub chart_data: &'static str,
    /// What a blank value is called where it names something: a chart's category or series, a
    /// cross-tab's heading, a slicer's line.
    pub blank: &'static str,
    /// What a total is called where it heads one (the stacks' totals of a chart's data).
    pub total: &'static str,
    /// Between a KPI tile's change and the period it is compared with ("▲ 8 % vs Nov 2026").
    pub versus: &'static str,
    /// Before a quarter's and an ISO week's number ("Q4 2026", "W48 2026").
    pub quarter: &'static str,
    pub week: &'static str,
    /// What a drop-down slicer shows when its field isn't filtered: every value is kept.
    pub all: &'static str,
    /// What heads the buttons of a report's bookmarks in an interactive page.
    pub bookmarks: &'static str,
    /// What follows a field's name where it names a total that isn't a sum (a cross-tab's
    /// values: "amount (count)"): a count, an average, a minimum, a maximum.
    pub functions: [&'static str; 4],
}

impl LocaleStyle {
    /// The name of `field`'s total by `function`: the field's alone for a sum, else the field's
    /// and this language's word for the function ("amount (count)", "jours (moyenne)").
    pub fn total_name(&self, field: &str, function: crate::AggregateFn) -> String {
        let [count, average, min, max] = self.functions;
        let word = match function {
            crate::AggregateFn::Sum => return field.to_owned(),
            crate::AggregateFn::Count => count,
            crate::AggregateFn::Avg => average,
            crate::AggregateFn::Min => min,
            crate::AggregateFn::Max => max,
        };
        format!("{field} ({word})")
    }
}

const NNBSP: char = '\u{202F}';

/// Known locales. Matching takes the full tag first (`de-CH`), then its language (`de`).
pub const LOCALES: &[LocaleStyle] = &[
    LocaleStyle {
        tag: "en",
        decimal: '.',
        group: ',',
        unit_space: "",
        date_pattern: "%Y-%m-%d",
        names: chrono::Locale::en_US,
        yes: "Yes",
        no: "No",
        target: "Target",
        chart_data: "Chart data",
        blank: "(blank)",
        total: "Total",
        versus: "vs",
        quarter: "Q",
        week: "W",
        all: "All",
        bookmarks: "Bookmarks",
        functions: ["count", "average", "min", "max"],
    },
    LocaleStyle {
        tag: "en-US",
        decimal: '.',
        group: ',',
        unit_space: "",
        date_pattern: "%m/%d/%Y",
        names: chrono::Locale::en_US,
        yes: "Yes",
        no: "No",
        target: "Target",
        chart_data: "Chart data",
        blank: "(blank)",
        total: "Total",
        versus: "vs",
        quarter: "Q",
        week: "W",
        all: "All",
        bookmarks: "Bookmarks",
        functions: ["count", "average", "min", "max"],
    },
    LocaleStyle {
        tag: "en-GB",
        decimal: '.',
        group: ',',
        unit_space: "",
        date_pattern: "%d/%m/%Y",
        names: chrono::Locale::en_GB,
        yes: "Yes",
        no: "No",
        target: "Target",
        chart_data: "Chart data",
        blank: "(blank)",
        total: "Total",
        versus: "vs",
        quarter: "Q",
        week: "W",
        all: "All",
        bookmarks: "Bookmarks",
        functions: ["count", "average", "min", "max"],
    },
    LocaleStyle {
        tag: "fr",
        decimal: ',',
        group: NNBSP,
        unit_space: "\u{a0}",
        date_pattern: "%d/%m/%Y",
        names: chrono::Locale::fr_FR,
        yes: "Oui",
        no: "Non",
        target: "Objectif",
        chart_data: "Données des graphiques",
        blank: "(vide)",
        total: "Total",
        versus: "vs",
        quarter: "T",
        week: "S",
        all: "Tout",
        bookmarks: "Signets",
        functions: ["nombre", "moyenne", "min.", "max."],
    },
    LocaleStyle {
        tag: "fr-CH",
        decimal: '.',
        group: '\u{2019}',
        unit_space: "\u{a0}",
        date_pattern: "%d.%m.%Y",
        names: chrono::Locale::fr_CH,
        yes: "Oui",
        no: "Non",
        target: "Objectif",
        chart_data: "Données des graphiques",
        blank: "(vide)",
        total: "Total",
        versus: "vs",
        quarter: "T",
        week: "S",
        all: "Tout",
        bookmarks: "Signets",
        functions: ["nombre", "moyenne", "min.", "max."],
    },
    LocaleStyle {
        tag: "de",
        decimal: ',',
        group: '.',
        unit_space: "\u{a0}",
        date_pattern: "%d.%m.%Y",
        names: chrono::Locale::de_DE,
        yes: "Ja",
        no: "Nein",
        target: "Ziel",
        chart_data: "Diagrammdaten",
        blank: "(leer)",
        total: "Gesamt",
        versus: "ggü.",
        quarter: "Q",
        week: "KW",
        all: "Alle",
        bookmarks: "Lesezeichen",
        functions: ["Anzahl", "Durchschnitt", "Min.", "Max."],
    },
    LocaleStyle {
        tag: "de-CH",
        decimal: '.',
        group: '\u{2019}',
        unit_space: "\u{a0}",
        date_pattern: "%d.%m.%Y",
        names: chrono::Locale::de_CH,
        yes: "Ja",
        no: "Nein",
        target: "Ziel",
        chart_data: "Diagrammdaten",
        blank: "(leer)",
        total: "Gesamt",
        versus: "ggü.",
        quarter: "Q",
        week: "KW",
        all: "Alle",
        bookmarks: "Lesezeichen",
        functions: ["Anzahl", "Durchschnitt", "Min.", "Max."],
    },
    LocaleStyle {
        tag: "es",
        decimal: ',',
        group: '.',
        unit_space: "\u{a0}",
        date_pattern: "%d/%m/%Y",
        names: chrono::Locale::es_ES,
        yes: "Sí",
        no: "No",
        target: "Objetivo",
        chart_data: "Datos de los gráficos",
        blank: "(vacío)",
        total: "Total",
        versus: "frente a",
        quarter: "T",
        week: "S",
        all: "Todo",
        bookmarks: "Marcadores",
        functions: ["recuento", "promedio", "mín.", "máx."],
    },
    LocaleStyle {
        tag: "it",
        decimal: ',',
        group: '.',
        unit_space: "\u{a0}",
        date_pattern: "%d/%m/%Y",
        names: chrono::Locale::it_IT,
        yes: "Sì",
        no: "No",
        target: "Obiettivo",
        chart_data: "Dati dei grafici",
        blank: "(vuoto)",
        total: "Totale",
        versus: "rispetto a",
        quarter: "T",
        week: "S",
        all: "Tutto",
        bookmarks: "Segnalibri",
        functions: ["conteggio", "media", "min.", "max."],
    },
    LocaleStyle {
        tag: "nl",
        decimal: ',',
        group: '.',
        unit_space: "\u{a0}",
        date_pattern: "%d-%m-%Y",
        names: chrono::Locale::nl_NL,
        yes: "Ja",
        no: "Nee",
        target: "Doel",
        chart_data: "Grafiekgegevens",
        blank: "(leeg)",
        total: "Totaal",
        versus: "t.o.v.",
        quarter: "K",
        week: "W",
        all: "Alle",
        bookmarks: "Bladwijzers",
        functions: ["aantal", "gemiddelde", "min.", "max."],
    },
    LocaleStyle {
        tag: "pt",
        decimal: ',',
        group: '.',
        unit_space: "\u{a0}",
        date_pattern: "%d/%m/%Y",
        names: chrono::Locale::pt_PT,
        yes: "Sim",
        no: "Não",
        target: "Meta",
        chart_data: "Dados dos gráficos",
        blank: "(vazio)",
        total: "Total",
        versus: "vs.",
        quarter: "T",
        week: "S",
        all: "Tudo",
        bookmarks: "Marcadores",
        functions: ["contagem", "média", "mín.", "máx."],
    },
];

/// The style for a locale tag, if known (case-insensitive, `_` or `-`).
pub fn locale_style(tag: &str) -> Option<LocaleStyle> {
    let tag = tag.replace('_', "-");
    let exact = LOCALES.iter().find(|l| l.tag.eq_ignore_ascii_case(&tag));
    let language = || {
        let lang = tag.split('-').next().unwrap_or("");
        LOCALES.iter().find(|l| l.tag.eq_ignore_ascii_case(lang))
    };
    exact.or_else(language).copied()
}

/// The style for a locale tag, `en` when unknown.
pub fn locale_or_default(tag: &str) -> LocaleStyle {
    locale_style(tag).unwrap_or(DEFAULT_LOCALE)
}

const DEFAULT_LOCALE: LocaleStyle = LocaleStyle {
    tag: "en",
    decimal: '.',
    group: ',',
    unit_space: "",
    date_pattern: "%Y-%m-%d",
    names: chrono::Locale::en_US,
    yes: "Yes",
    no: "No",
    target: "Target",
    chart_data: "Chart data",
    blank: "(blank)",
    total: "Total",
    versus: "vs",
    quarter: "Q",
    week: "W",
    all: "All",
    bookmarks: "Bookmarks",
    functions: ["count", "average", "min", "max"],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_total_is_named_by_its_field_and_unless_a_sum_its_function_in_each_language() {
        use crate::AggregateFn;
        let name = |tag: &str, f| locale_style(tag).map(|l| l.total_name("amount", f));
        assert_eq!(name("en", AggregateFn::Sum).as_deref(), Some("amount"));
        assert_eq!(name("en", AggregateFn::Count).as_deref(), Some("amount (count)"));
        assert_eq!(name("fr", AggregateFn::Avg).as_deref(), Some("amount (moyenne)"));
        assert_eq!(name("de-CH", AggregateFn::Count).as_deref(), Some("amount (Anzahl)"));
        assert_eq!(name("es", AggregateFn::Max).as_deref(), Some("amount (máx.)"));
        assert_eq!(DEFAULT_LOCALE.total_name("amount", AggregateFn::Min), "amount (min)");
        // Every language has its four words.
        assert!(LOCALES.iter().all(|l| l.functions.iter().all(|w| !w.trim().is_empty())));
    }

    #[test]
    fn locales_match_by_tag_then_language() {
        assert_eq!(locale_style("fr_FR").map(|l| l.tag), Some("fr"));
        assert_eq!(locale_style("DE-ch").map(|l| l.tag), Some("de-CH"));
        assert_eq!(locale_style("en-US").map(|l| l.date_pattern), Some("%m/%d/%Y"));
        assert!(locale_style("xx").is_none());
        assert_eq!(locale_or_default("xx").tag, "en");
        assert_eq!(LOCALES.first(), Some(&DEFAULT_LOCALE));
    }

    #[test]
    fn formats_read_from_json_with_defaults() {
        let f: Format = serde_json::from_str(r#"{"kind":"currency","symbol":"€","symbol_after":true}"#).unwrap();
        assert_eq!(f, Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true });
        let n: Format = serde_json::from_str(r#"{"kind":"number"}"#).unwrap();
        assert_eq!(n, Format::Number { decimals: 0, grouping: true });
    }
}
