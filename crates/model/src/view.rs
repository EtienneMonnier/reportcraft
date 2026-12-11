//! What a viewer keeps of a report's rows: filters on its fields, and bookmarks that save some
//! in the report under a name, as Power BI's bookmarks do. Filters narrow what is shown, printed
//! and exported, never the report itself; a bookmark is saved in the report only when asked.

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Most filters a viewer sets at once, a bookmark's included.
pub const MAX_FILTERS: usize = 32;
/// Most values one filter keeps.
pub const MAX_FILTER_VALUES: usize = 1000;
/// Most bookmarks a report saves.
pub const MAX_BOOKMARKS: usize = 64;
/// Longest name of a bookmark, in characters.
pub const MAX_BOOKMARK_NAME: usize = 80;

/// A viewer's filter: the rows whose `field` reads one of `values` (as `Value::to_string` writes
/// them, as `Pick::value` does), and lies within `range`. Either may be left out.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Filter {
    pub field: String,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
}

/// The values a filter keeps between two bounds, both kept, either left open: a number is
/// compared as a number, a date by its day (`2026-03-31` keeps the whole of that day).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Range {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// Filters saved in the report under a name: applying it replaces the viewer's filters with
/// these (none: every row again).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub name: String,
    #[serde(default)]
    pub filters: Vec<Filter>,
}

/// Whether `name` can name a bookmark: not blank, at most `MAX_BOOKMARK_NAME` characters, no
/// control character.
pub fn bookmark_name_is_valid(name: &str) -> bool {
    !name.trim().is_empty() && name.chars().count() <= MAX_BOOKMARK_NAME && !name.chars().any(char::is_control)
}

/// The report's bookmarks: at most `MAX_BOOKMARKS`, each named once (whatever the case), with at
/// most `MAX_FILTERS` filters of a field each, keeping at most `MAX_FILTER_VALUES` values.
pub(crate) fn validate_bookmarks(bookmarks: &[Bookmark]) -> Result<()> {
    if bookmarks.len() > MAX_BOOKMARKS {
        return Err(Error::TooLarge(format!("more than {MAX_BOOKMARKS} bookmarks")));
    }
    for (i, b) in bookmarks.iter().enumerate() {
        if !bookmark_name_is_valid(&b.name) {
            return Err(Error::Invalid(format!(
                "bookmark `{}`: a name is 1 to {MAX_BOOKMARK_NAME} characters, not blank, without control characters",
                b.name
            )));
        }
        if bookmarks.iter().take(i).any(|o| o.name.trim().eq_ignore_ascii_case(b.name.trim())) {
            return Err(Error::Invalid(format!("two bookmarks are named `{}`", b.name.trim())));
        }
        if b.filters.len() > MAX_FILTERS {
            return Err(Error::TooLarge(format!("bookmark `{}`: more than {MAX_FILTERS} filters", b.name)));
        }
        for (k, f) in b.filters.iter().enumerate() {
            if f.field.trim().is_empty() {
                return Err(Error::Invalid(format!("bookmark `{}`: filter {k} has no field", b.name)));
            }
            if b.filters.iter().take(k).any(|o| o.field.eq_ignore_ascii_case(&f.field)) {
                return Err(Error::Invalid(format!("bookmark `{}`: two filters on `{}`", b.name, f.field)));
            }
            if f.values.len() > MAX_FILTER_VALUES {
                return Err(Error::TooLarge(format!(
                    "bookmark `{}`: the filter on `{}` keeps more than {MAX_FILTER_VALUES} values",
                    b.name, f.field
                )));
            }
        }
    }
    Ok(())
}
