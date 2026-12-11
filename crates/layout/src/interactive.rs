//! Interactive HTML: the report laid out again under each filter a click can set, the views
//! written into one page that a few lines of script switch between. A click on a chart's bar,
//! point, wedge or legend, on a cross-tab's heading or on a slicer's line shows the report
//! filtered on it, and a second click shows it whole again, as in the designer's preview; a
//! drop-down slicer opens its values; the report's bookmarks are buttons above the page. One
//! value is clicked at a time, over the filters the page was exported with or a bookmark's; a
//! set of filters is laid out once, whichever way a click reaches it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;

use reportcraft_core::{Cancel, Error, Result, RowSet};
use reportcraft_model::{LocaleStyle, Report};

use crate::html::{self, escape};
use crate::{Datasets, Document, Filter, Item, Page, Params, PictureFiles};

/// Most views an interactive page holds, and pages over all of them: past either, the clicks
/// left are written without a view (a click on them does nothing), with a warning.
pub const MAX_VIEWS: usize = 100;
pub const MAX_VIEW_PAGES: usize = 1_000;
/// Most clicks a root's page offers that are looked at (a drop-down offers every value of its
/// field); the others are left without a view.
const MAX_CLICKS: usize = 1_000;

/// Tallest a drop-down's list of values grows before it scrolls.
const MENU_MAX_MM: f64 = 60.0;
/// The height of one of its lines, to place it above the slicer when it doesn't fit below.
const MENU_LINE_MM: f64 = 5.0;

/// An interactive page, and what it holds.
#[derive(Debug, Clone)]
pub struct Interactive {
    pub html: String,
    /// The pages of the view shown first: the report under the filters it was exported with.
    pub pages: usize,
    pub views: usize,
    /// The layout's warnings for the first view, then what was left out of the page.
    pub warnings: Vec<String>,
}

/// What a click asks for, from a root's filters: a value alone (a second click takes it away, as
/// on a chart), a drop-down's value, or a drop-down's "All".
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Click {
    Value(String, String),
    Choice(String, String),
    All(String),
}

impl Click {
    /// The filters it sets from `from`.
    fn filters(&self, from: &[Filter]) -> Vec<Filter> {
        match self {
            Click::Value(field, value) => clicked(from, field, value),
            Click::Choice(field, value) => with_value(from, field, value),
            Click::All(field) => without(from, field),
        }
    }

    /// Whether it sets `from` itself: "All" over a field `from` doesn't filter, or the value
    /// `from` keeps alone already (a value's click always changes something).
    fn keeps(&self, from: &[Filter]) -> bool {
        let on = |field: &str| from.iter().find(|f| f.field.eq_ignore_ascii_case(field));
        match self {
            Click::Value(..) => false,
            Click::Choice(field, value) => on(field).is_some_and(|f| f.range.is_none() && f.values == [value.as_str()]),
            Click::All(field) => on(field).is_none(),
        }
    }
}

/// The report under some filters: a root's (the filters it was exported with, or a bookmark's),
/// or a click away from the root it was first reached from, whose filters its clicks start from.
struct View {
    root: usize,
    filters: Vec<Filter>,
    doc: Document,
}

#[derive(Default)]
struct Views {
    views: Vec<View>,
    pages: usize,
    /// The view a click from a root shows.
    targets: HashMap<(usize, Click), usize>,
    /// A drop-down's lines from a root, by field: what each reads, and the view it shows.
    menus: HashMap<(usize, String), Vec<(String, usize)>>,
    /// Clicks and bookmarks the page has no room for.
    clicks_left_out: usize,
    bookmarks_left_out: usize,
}

impl Views {
    /// The first view of `filters`.
    fn find(&self, filters: &[Filter]) -> Option<usize> {
        self.views.iter().position(|v| v.filters == filters)
    }

    /// Whether another view may be laid out.
    fn room(&self) -> bool {
        self.views.len() < MAX_VIEWS && self.pages < MAX_VIEW_PAGES
    }

    /// Adds a view, a root of its own without `root`; `None` when its pages don't fit (the
    /// first view always does). A drop-down's values are kept only in the menus.
    fn add(&mut self, root: Option<usize>, filters: Vec<Filter>, mut doc: Document) -> Option<usize> {
        let at = self.views.len();
        let pages = self.pages.saturating_add(doc.pages.len());
        if at > 0 && (at >= MAX_VIEWS || pages > MAX_VIEW_PAGES) {
            return None;
        }
        if root.is_some() {
            forget_choices(&mut doc);
        }
        self.pages = pages;
        self.views.push(View { root: root.unwrap_or(at), filters, doc });
        Some(at)
    }

    fn filters(&self, at: usize) -> &[Filter] {
        self.views.get(at).map_or(&[], |v| v.filters.as_slice())
    }
}

/// Empties the drop-downs' lists of values of `doc` (the menus hold what they show).
fn forget_choices(doc: &mut Document) {
    for pick in doc.pages.iter_mut().flat_map(|p| &mut p.items).filter_map(|i| i.pick.as_mut()) {
        if let Some(c) = pick.choices.as_mut() {
            c.values = Vec::new();
        }
    }
}

/// The report as one HTML page whose clicks filter it, over `rows` under `filters` first (the
/// viewer's), then a click away from those and from each of the report's bookmarks. Ctrl+click
/// (several values) and range slicers stay in the designer: a range slicer shows its bounds.
pub fn interactive_html(
    report: &Report,
    rows: &RowSet,
    datasets: &Datasets,
    params: &Params,
    cancel: &Cancel,
    files: &dyn PictureFiles,
    filters: &[Filter],
) -> Result<Interactive> {
    let (set, bookmarks) = build(report, rows, (datasets, params, cancel, files), filters)?;
    let Some(first) = set.views.first() else { return Err(Error::Invalid("nothing to write".into())) };
    let locale = reportcraft_model::locale_or_default(&first.doc.locale);
    let mut warnings = first.doc.warnings.clone();
    if set.clicks_left_out > 0 || set.bookmarks_left_out > 0 {
        warnings.push(format!(
            "The interactive page holds at most {MAX_VIEWS} views and {MAX_VIEW_PAGES} pages: {} values a click filters on have no view (a click on them does nothing){}.",
            set.clicks_left_out,
            if set.bookmarks_left_out > 0 { format!(", and {} bookmarks have no button", set.bookmarks_left_out) } else { String::new() }
        ));
    }
    Ok(Interactive { html: write(&set, &bookmarks, &locale), pages: first.doc.pages.len(), views: set.views.len(), warnings })
}

/// The views: the report under `filters`, under each bookmark's (with their names), then a
/// click away from each, as long as there is room.
fn build<'r>(
    report: &'r Report,
    rows: &RowSet,
    (datasets, params, cancel, files): crate::Inputs<'_>,
    filters: &[Filter],
) -> Result<(Views, Vec<(&'r str, usize)>)> {
    report.validate()?;
    let computed = crate::results::prepared(report, rows, datasets, params, cancel)?;
    let all = computed.as_ref().unwrap_or(rows);
    let lay_out = |f: &[Filter]| crate::lay_out_view(report, all, (datasets, params, cancel, files), f);
    let mut set = Views::default();
    set.add(None, filters.to_vec(), lay_out(filters)?);
    let mut bookmarks: Vec<(&str, usize)> = Vec::new();
    for b in &report.bookmarks {
        match set.room().then(|| lay_out(&b.filters)).transpose()?.and_then(|doc| set.add(None, b.filters.clone(), doc)) {
            Some(at) => bookmarks.push((b.name.as_str(), at)),
            None => set.bookmarks_left_out += 1,
        }
    }
    let all_word = set.views.first().map_or(String::new(), |v| reportcraft_model::locale_or_default(&v.doc.locale).all.to_owned());
    let roots: Vec<usize> = std::iter::once(0).chain(bookmarks.iter().map(|(_, at)| *at)).collect();
    for root in roots {
        let Some(view) = set.views.get_mut(root) else { continue };
        let offered = clicks(&view.doc, &all_word);
        forget_choices(&mut view.doc);
        let from = view.filters.clone();
        for (k, (click, text)) in offered.into_iter().enumerate() {
            if k % 64 == 0 {
                cancel.check("the interactive page")?;
            }
            let go = if k >= MAX_CLICKS { None } else { follow(&mut set, (root, &from), &click, &lay_out)? };
            match go {
                Some(at) => {
                    if let Click::Choice(field, _) | Click::All(field) = &click {
                        set.menus.entry((root, field.clone())).or_default().push((text, at));
                    }
                    set.targets.insert((root, click), at);
                }
                None => set.clicks_left_out += 1,
            }
        }
    }
    Ok((set, bookmarks))
}

/// The view `click` shows from the root `root` (its filters `from`): the root itself, a view of
/// the same filters, or a new one when there is room.
fn follow(
    set: &mut Views,
    (root, from): (usize, &[Filter]),
    click: &Click,
    lay_out: &dyn Fn(&[Filter]) -> Result<Document>,
) -> Result<Option<usize>> {
    if click.keeps(from) {
        return Ok(Some(root));
    }
    let to = click.filters(from);
    if let Some(at) = set.find(&to) {
        return Ok(Some(at));
    }
    if !set.room() {
        return Ok(None);
    }
    let doc = lay_out(&to)?;
    Ok(set.add(Some(root), to, doc))
}

/// The page: each view a section, the first shown, then the script that switches them.
fn write(set: &Views, bookmarks: &[(&str, usize)], locale: &LocaleStyle) -> String {
    let mut out = String::new();
    let Some(first) = set.views.first() else { return out };
    html::head(&mut out, &first.doc, STYLE);
    for (i, view) in set.views.iter().enumerate() {
        let _ = writeln!(out, "<section class=\"rc-view\" data-view=\"{i}\"{}>", if i == 0 { "" } else { " hidden" });
        bar(&mut out, set, i, bookmarks, locale);
        for (p, page) in view.doc.pages.iter().enumerate() {
            let (marks, menus) = page_marks(set, (i, p), page, view.doc.height_mm);
            html::sheet(&mut out, page, &view.doc, (true, &|k| marks.get(&k).cloned().unwrap_or_default()), &menus);
        }
        out.push_str("</section>\n");
    }
    out.push_str(SCRIPT);
    out.push_str("</body></html>\n");
    out
}

/// `filters` with `field` keeping `value` alone (its range dropped), in its place or last.
fn with_value(filters: &[Filter], field: &str, value: &str) -> Vec<Filter> {
    let mut out = filters.to_vec();
    match out.iter_mut().find(|f| f.field.eq_ignore_ascii_case(field)) {
        Some(f) => {
            f.values = vec![value.to_owned()];
            f.range = None;
        }
        None => out.push(Filter { field: field.to_owned(), values: vec![value.to_owned()], range: None }),
    }
    out
}

/// `filters` without the one on `field`.
fn without(filters: &[Filter], field: &str) -> Vec<Filter> {
    filters.iter().filter(|f| !f.field.eq_ignore_ascii_case(field)).cloned().collect()
}

/// What a click on `field` = `value` sets from `filters`: the value alone, or no filter on the
/// field when that value alone was kept, as a click in the designer's preview does.
fn clicked(filters: &[Filter], field: &str, value: &str) -> Vec<Filter> {
    let alone = filters.iter().any(|f| f.field.eq_ignore_ascii_case(field) && f.values == [value]);
    if alone { without(filters, field) } else { with_value(filters, field, value) }
}

/// The clicks `doc`'s items offer, in their order, once each, with what a drop-down's line
/// reads (`all` for its "All").
fn clicks(doc: &Document, all: &str) -> Vec<(Click, String)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for pick in doc.pages.iter().flat_map(|p| &p.items).filter_map(|i| i.pick.as_ref()) {
        let offered: Vec<(Click, String)> = match &pick.choices {
            None => vec![(Click::Value(pick.field.clone(), pick.value.clone()), String::new())],
            Some(c) if !c.range => std::iter::once((Click::All(pick.field.clone()), all.to_owned()))
                .chain(c.values.iter().map(|v| (Click::Choice(pick.field.clone(), v.key.clone()), v.text.clone())))
                .collect(),
            Some(_) => Vec::new(),
        };
        for (click, text) in offered {
            if seen.insert(click.clone()) {
                out.push((click, text));
            }
        }
    }
    out
}

/// The attributes of a sheet's items (the view a click shows, or the drop-down it opens) and
/// the drop-downs' lists of values, for the sheet `p` of view `i`.
fn page_marks(set: &Views, (i, p): (usize, usize), page: &Page, height_mm: f64) -> (BTreeMap<usize, String>, String) {
    let mut marks = BTreeMap::new();
    let mut menus = String::new();
    let Some(view) = set.views.get(i) else { return (marks, menus) };
    let root = view.root;
    for (k, it) in page.items.iter().enumerate() {
        let Some(pick) = &it.pick else { continue };
        match &pick.choices {
            None => {
                let to = set.targets.get(&(root, Click::Value(pick.field.clone(), pick.value.clone())));
                // The same click again shows the root again.
                if let Some(go) = to.map(|&t| if t == i && i != root { root } else { t }) {
                    marks.insert(k, format!(" data-go=\"{go}\""));
                }
            }
            Some(c) if !c.range => {
                let Some(entries) = set.menus.get(&(root, pick.field.clone())) else { continue };
                let id = format!("m{i}-{p}-{k}");
                // Anywhere on the slicer opens its values: its frame and what is drawn in it.
                for (j, other) in page.items.iter().enumerate() {
                    if j == k || (other.pick.is_none() && inside(other, it)) {
                        marks.insert(j, format!(" data-menu=\"{id}\""));
                    }
                }
                menu(&mut menus, (&id, it, height_mm), entries, i);
            }
            Some(_) => {}
        }
    }
    (marks, menus)
}

/// Whether `it` lies within `frame`.
fn inside(it: &Item, frame: &Item) -> bool {
    const EPS: f64 = 0.01;
    it.x_mm >= frame.x_mm - EPS
        && it.y_mm >= frame.y_mm - EPS
        && it.x_mm + it.width_mm <= frame.x_mm + frame.width_mm + EPS
        && it.y_mm + it.height_mm <= frame.y_mm + frame.height_mm + EPS
}

/// A drop-down's values, hidden until a click on it: under the slicer, or above it when the
/// sheet ends first; the value of the view shown in bold.
fn menu(out: &mut String, (id, at, height_mm): (&str, &Item, f64), entries: &[(String, usize)], current: usize) {
    let tall = (entries.len() as f64 * MENU_LINE_MM + 2.0).min(MENU_MAX_MM);
    let below = at.y_mm + at.height_mm;
    let top = if below + tall > height_mm { (at.y_mm - tall).max(0.0) } else { below };
    let _ = write!(
        out,
        "<div class=\"rc-menu\" id=\"{id}\" hidden style=\"left:{:.2}mm;top:{top:.2}mm;min-width:{:.2}mm;max-height:{MENU_MAX_MM}mm\">",
        at.x_mm, at.width_mm
    );
    for (text, go) in entries {
        let on = if *go == current { " class=\"on\"" } else { "" };
        let _ = write!(out, "<div{on} data-go=\"{go}\">{}</div>", escape(text));
    }
    out.push_str("</div>\n");
}

/// Above a view's sheets: the report's bookmarks, the one shown marked (a click on it shows the
/// first view again), then the view's filters, those a click set with a × that takes it back.
fn bar(out: &mut String, set: &Views, i: usize, bookmarks: &[(&str, usize)], locale: &LocaleStyle) {
    let Some(view) = set.views.get(i) else { return };
    if bookmarks.is_empty() && view.filters.is_empty() {
        return;
    }
    let root = view.root;
    let from = set.filters(root);
    out.push_str("<nav class=\"rc-bar\">");
    if !bookmarks.is_empty() {
        let _ = write!(out, "<span>{}</span>", escape(locale.bookmarks));
        for (name, at) in bookmarks {
            let (class, go) = if *at == root { (" class=\"on\"", 0) } else { ("", *at) };
            let _ = write!(out, "<button type=\"button\"{class} data-go=\"{go}\">{}</button>", escape(name));
        }
    }
    for f in &view.filters {
        let text = escape(&format!("{} = {}", f.field, filter_text(f, locale)));
        if from.contains(f) {
            let _ = write!(out, "<span class=\"chip\">{text}</span>");
        } else {
            let _ = write!(out, "<button type=\"button\" class=\"chip\" data-go=\"{root}\">{text} ×</button>");
        }
    }
    out.push_str("</nav>\n");
}

/// A filter as its chip reads: its values (a blank one named), then its range.
fn filter_text(f: &Filter, locale: &LocaleStyle) -> String {
    let named = |v: &String| if v.trim().is_empty() { locale.blank.to_owned() } else { v.clone() };
    let range = f.range.as_ref().map(|r| format!("{} – {}", r.from.as_deref().unwrap_or("…"), r.to.as_deref().unwrap_or("…")));
    f.values.iter().map(named).chain(range).collect::<Vec<_>>().join(", ")
}

/// What the interactive page adds to the sheets' style: the bar, the clickable items, the
/// drop-downs; none of it printed.
const STYLE: &str = "[hidden]{display:none!important}\
     .rc-bar{position:sticky;top:0;z-index:2;display:flex;flex-wrap:wrap;align-items:center;gap:4px 6px;padding:6px 10px;\
     background:#f4f4f4;border-bottom:1px solid #c8c8c8;font-size:13px}\
     .rc-bar button{font:inherit;padding:2px 9px;border:1px solid #b8b8b8;border-radius:11px;background:#fff;cursor:pointer}\
     .rc-bar button.on{background:#dbe7f5;border-color:#6f93c0}\
     .rc-bar .chip{padding:2px 9px;border:1px solid #d0d0d0;border-radius:11px;background:#e6e6e6}\
     .go,[data-go],[data-menu]{cursor:pointer}\
     .page [data-go]:hover{opacity:.75}\
     .rc-menu{position:absolute;z-index:3;overflow-y:auto;background:#fff;border:1px solid #999;box-shadow:0 2px 6px rgba(0,0,0,.25);font-size:9pt}\
     .rc-menu div{padding:1mm 2.5mm;white-space:nowrap}\
     .rc-menu div:hover{background:#dbe7f5}\
     .rc-menu .on{font-weight:bold}\
     @media print{.rc-bar,.rc-menu{display:none!important}}";

/// Shows the view a click names, opens and closes the drop-downs. Values never reach it: the
/// page's attributes hold view numbers and ids only.
const SCRIPT: &str = "<script>(function(){\
     function each(s,f){var l=document.querySelectorAll(s);for(var i=0;i<l.length;i++){f(l[i]);}}\
     function shut(){each('.rc-menu',function(m){m.hidden=true;});}\
     document.addEventListener('click',function(e){\
     var t=e.target&&e.target.closest?e.target.closest('[data-go],[data-menu]'):null;\
     if(!t){shut();return;}\
     var go=t.getAttribute('data-go');\
     if(go!==null){shut();each('section.rc-view',function(s){s.hidden=s.getAttribute('data-view')!==go;});return;}\
     var m=document.getElementById(t.getAttribute('data-menu'));\
     var open=m&&m.hidden;shut();if(open){m.hidden=false;}});\
     document.addEventListener('keydown',function(e){if(e.key==='Escape'){shut();}});\
     })();</script>\n";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoPictureFiles;
    use reportcraft_core::{Column, FieldType, Value};
    use reportcraft_model::Range;

    fn filter(field: &str, values: &[&str]) -> Filter {
        Filter { field: field.into(), values: values.iter().map(|v| (*v).to_owned()).collect(), range: None }
    }

    #[test]
    fn a_click_keeps_its_value_alone_and_a_second_click_takes_it_back() {
        let days = Filter { field: "days".into(), values: Vec::new(), range: Some(Range { from: Some("3".into()), to: None }) };
        let from = vec![filter("Branch", &["Lyon", "Paris"]), days.clone()];
        // A value of a filtered field replaces its values where they were, under the field's name.
        assert_eq!(clicked(&from, "branch", "Lyon"), [filter("Branch", &["Lyon"]), days.clone()]);
        // A range gives way to the value alone; a field not filtered yet comes last.
        assert_eq!(clicked(&from, "DAYS", "4"), [from[0].clone(), filter("days", &["4"])]);
        assert_eq!(clicked(&from, "item", "Tower"), [from[0].clone(), days.clone(), filter("item", &["Tower"])]);
        // The value kept alone: a second click takes the field's filter away.
        let lyon = clicked(&from, "branch", "Lyon");
        assert_eq!(clicked(&lyon, "branch", "Lyon"), std::slice::from_ref(&days));
        assert_eq!(without(&from, "BRANCH"), std::slice::from_ref(&days));
        // A drop-down's value or "All" that changes nothing sets no view of its own.
        let choice = |v: &str| Click::Choice("branch".into(), v.into());
        assert!(choice("Lyon").keeps(&lyon) && !choice("Paris").keeps(&lyon) && !choice("Lyon").keeps(&from));
        assert!(Click::All("item".into()).keeps(&from) && !Click::All("days".into()).keeps(&from));
        assert!(!Click::Value("branch".into(), "Lyon".into()).keeps(&lyon));
        assert_eq!(Click::All("Days".into()).filters(&from), [from[0].clone()]);
        assert_eq!(choice("Paris").filters(&lyon), [filter("Branch", &["Paris"]), days]);
    }

    fn rentals() -> RowSet {
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let row = |branch: &str, quarter: &str, days: i64, amount: f64| {
            vec![Value::Text(branch.into()), Value::Text(quarter.into()), Value::Int(days), Value::Number(amount)]
        };
        RowSet {
            columns: vec![
                col("branch", FieldType::Text),
                col("quarter", FieldType::Text),
                col("days", FieldType::Number),
                col("amount", FieldType::Number),
            ],
            rows: vec![row("Lyon", "Q1", 3, 100.0), row("Paris", "Q1", 12, 50.0), row("Lyon", "Q2", 5, 30.0), row("Annecy", "Q2", 9, 20.0)],
        }
    }

    /// A chart of the branches, a drop-down of the quarters and a range of days, in French, with
    /// a bookmark on Paris.
    fn dashboard() -> Report {
        let r = Report::from_json(
            r#"{"format_version": 1, "title": "t", "locale": "fr",
                "page": {"width_mm": 210, "height_mm": 297, "margin_mm": 10, "fit_to_content": true},
                "report_header": {"height_mm": 40, "elements": [
                  {"x_mm": 0, "y_mm": 0, "width_mm": 80, "height_mm": 40,
                   "content": {"kind": "chart", "chart": "bar", "category": "branch", "value": "amount", "function": "sum"}},
                  {"x_mm": 85, "y_mm": 0, "width_mm": 40, "height_mm": 14, "content": {"kind": "slicer", "field": "quarter", "display": "dropdown"}},
                  {"x_mm": 85, "y_mm": 20, "width_mm": 40, "height_mm": 16, "content": {"kind": "slicer", "field": "days", "display": "range"}}]},
                "bookmarks": [{"name": "Paris <seul>", "filters": [{"field": "branch", "values": ["Paris"]}]}]}"#,
        );
        r.unwrap_or_else(|e| panic!("{e}"))
    }

    fn inputs() -> (Datasets, Params, Cancel) {
        (Datasets::new(), Params::new(), Cancel::default())
    }

    #[test]
    fn each_click_of_a_dashboard_has_its_view_laid_out_once_and_a_second_click_goes_back() {
        let (report, data, (datasets, params, cancel)) = (dashboard(), rentals(), inputs());
        let (set, bookmarks) = build(&report, &data, (&datasets, &params, &cancel, &NoPictureFiles), &[]).unwrap();
        assert_eq!(bookmarks, [("Paris <seul>", 1)]);
        // The page as exported, the bookmark, then the branches and the quarters a click away
        // (Paris is the bookmark's view); from the bookmark, its quarters. A range of days
        // isn't clicked.
        let q = |quarter: &str| filter("quarter", &[quarter]);
        let paris = filter("branch", &["Paris"]);
        let expected = [
            vec![],
            vec![paris.clone()],
            vec![filter("branch", &["Lyon"])],
            vec![filter("branch", &["Annecy"])],
            vec![q("Q1")],
            vec![q("Q2")],
            vec![paris.clone(), q("Q1")],
            vec![paris, q("Q2")],
        ];
        assert_eq!(set.views.iter().map(|v| v.filters.clone()).collect::<Vec<_>>(), expected);
        assert_eq!(set.views.iter().map(|v| v.root).collect::<Vec<_>>(), [0, 1, 0, 0, 0, 0, 1, 1]);
        assert_eq!((set.clicks_left_out, set.bookmarks_left_out), (0, 0));
        // Where a click on a branch goes: its view, back again on a second click, the bookmark's
        // view for Paris; from the bookmark, Paris again takes its filter away.
        let locale = reportcraft_model::locale_or_default("fr");
        let go = |i: usize, value: &str| {
            let doc = &set.views.get(i).unwrap().doc;
            let page = doc.pages.first().unwrap();
            let (marks, _) = page_marks(&set, (i, 0), page, doc.height_mm);
            let k = page.items.iter().position(|it| it.pick.as_ref().is_some_and(|p| p.value == value && p.choices.is_none()));
            k.and_then(|k| marks.get(&k).cloned())
        };
        let to = |v: usize| Some(format!(" data-go=\"{v}\""));
        assert_eq!((go(0, "Lyon"), go(0, "Paris"), go(0, "Annecy")), (to(2), to(1), to(3)));
        assert_eq!((go(2, "Lyon"), go(2, "Annecy")), (to(0), to(3)));
        assert_eq!((go(1, "Paris"), go(1, "Lyon")), (to(0), to(2)));
        // From the bookmark and Q1, Lyon (faded: Annecy has nothing in Q1) in place of the
        // bookmark's branch: the page's own view of Lyon.
        assert_eq!((go(6, "Lyon"), go(6, "Annecy")), (to(2), None));
        // The drop-down opens its values from anywhere on it, the view shown in bold; the range
        // slicer opens nothing.
        let html = write(&set, &bookmarks, &locale);
        assert!(html.contains(r#"<div class="on" data-go="0">Tout</div><div data-go="4">Q1</div><div data-go="5">Q2</div>"#), "{html}");
        assert!(html.contains(r#"<div class="on" data-go="1">Tout</div><div data-go="6">Q1</div><div data-go="7">Q2</div>"#), "{html}");
        assert!(html.contains(r#"<div data-go="1">Tout</div><div class="on" data-go="6">Q1</div>"#), "{html}");
        let first = set.views.first().unwrap();
        let page = first.doc.pages.first().unwrap();
        let (marks, _) = page_marks(&set, (0, 0), page, first.doc.height_mm);
        let menus = page.items.iter().enumerate().filter(|(k, _)| marks.get(k).is_some_and(|m| m.contains("data-menu"))).count();
        assert!(menus >= 3, "the drop-down's frame, its value and its arrow: {menus}");
        let range = page.items.iter().position(|i| i.pick.as_ref().is_some_and(|p| p.choices.as_ref().is_some_and(|c| c.range)));
        assert!(range.is_some_and(|k| !marks.contains_key(&k)));
        // The bar: the bookmark's button (escaped, in the report's language), on in its views,
        // the filters a click set with a × that goes back.
        assert!(
            html.contains(r#"<nav class="rc-bar"><span>Signets</span><button type="button" data-go="1">Paris &lt;seul&gt;</button></nav>"#),
            "{html}"
        );
        assert!(
            html.contains(r#"<button type="button" class="on" data-go="0">Paris &lt;seul&gt;</button><span class="chip">branch = Paris</span><button type="button" class="chip" data-go="1">quarter = Q1 ×</button>"#),
            "{html}"
        );
        // Every view a section, the first one shown, then the script.
        assert_eq!(html.matches("<section class=\"rc-view\"").count(), 8);
        assert!(html.contains("<section class=\"rc-view\" data-view=\"0\">") && html.contains("<section class=\"rc-view\" data-view=\"7\" hidden>"));
        assert!(html.contains("<script>") && html.ends_with("</script>\n</body></html>\n"));
    }

    #[test]
    fn a_drop_down_of_many_values_lists_those_with_a_view_and_the_views_keep_no_list() {
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let data = RowSet {
            columns: vec![col("code", FieldType::Text), col("amount", FieldType::Number)],
            rows: (0..1500).map(|i| vec![Value::Text(format!("C{i:04}")), Value::Number(1.0)]).collect(),
        };
        let report = Report::from_json(
            r#"{"format_version": 1, "title": "t",
                "report_header": {"height_mm": 14, "elements": [{"x_mm": 0, "y_mm": 0, "width_mm": 40, "height_mm": 14,
                  "content": {"kind": "slicer", "field": "code", "display": "dropdown"}}]}}"#,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let (datasets, params, cancel) = inputs();
        let (set, _) = build(&report, &data, (&datasets, &params, &cancel, &NoPictureFiles), &[]).unwrap();
        // "All" is the page as it is; 99 values have a view, the other 1,401 none.
        assert_eq!((set.views.len(), set.clicks_left_out), (MAX_VIEWS, 1401));
        let entries = set.menus.get(&(0, "code".to_owned())).map(Vec::as_slice).unwrap_or_default();
        assert_eq!(entries.len(), MAX_VIEWS);
        assert_eq!((entries.first(), entries.get(1)), (Some(&("All".to_owned(), 0)), Some(&("C0000".to_owned(), 1))));
        // The views keep the drop-down's frame and its place, not its 1,500 values.
        let lists: Vec<usize> = set
            .views
            .iter()
            .flat_map(|v| v.doc.pages.iter().flat_map(|p| &p.items))
            .filter_map(|i| i.pick.as_ref().and_then(|p| p.choices.as_ref()).map(|c| c.values.len()))
            .collect();
        assert!(lists.len() == MAX_VIEWS && lists.iter().all(|n| *n == 0), "{lists:?}");
    }

    #[test]
    fn past_a_hundred_views_the_values_left_have_no_view_and_a_warning_says_so() {
        // A cross-tab that grows: a heading for each of 150 branches, and one for its column.
        let col = |n: &str, t| Column { name: n.into(), field_type: t };
        let data = RowSet {
            columns: vec![col("branch", FieldType::Text), col("kind", FieldType::Text), col("amount", FieldType::Number)],
            rows: (0..150).map(|i| vec![Value::Text(format!("B{i:03}")), Value::Text("hire".into()), Value::Number(1.0)]).collect(),
        };
        let report = Report::from_json(
            r#"{"format_version": 1, "title": "t",
                "report_footer": {"height_mm": 30, "elements": [{"x_mm": 0, "y_mm": 0, "width_mm": 120, "height_mm": 30, "can_grow": true,
                  "content": {"kind": "crosstab", "rows": "branch", "columns": "kind", "value": "amount", "function": "sum"}}]}}"#,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let (datasets, params, cancel) = inputs();
        let page = interactive_html(&report, &data, &datasets, &params, &cancel, &NoPictureFiles, &[]).unwrap();
        assert_eq!(page.views, MAX_VIEWS);
        assert_eq!(page.html.matches("<section class=\"rc-view\"").count(), MAX_VIEWS);
        assert!(page.warnings.iter().any(|w| w.contains(": 52 values a click filters on have no view")), "151 clicks, 99 views: {:?}", page.warnings);
        // A branch left out is written without a view to go to.
        assert!(page.html.contains(r#"data-go="99""#) && !page.html.contains(r#"data-go="100""#));
    }
}
