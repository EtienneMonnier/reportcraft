//! Cut, copy, paste and duplicate the selected elements (Edit menu, Ctrl+X, Ctrl+C, Ctrl+V,
//! Ctrl+D). The designer keeps what was copied; it also goes to the system clipboard as JSON,
//! so it can be pasted into another designer window, and a paste whose text is such JSON pastes
//! those elements. Pasting adds them with `report.addElements`, one undo step.

use reportcraft_model::{Element, Report};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use crate::Designer;
use crate::canvas::SNAP_MM;

/// How far a paste into the band it was copied from moves the copy, right and down (mm), so that
/// it doesn't hide the original.
pub(crate) const PASTE_OFFSET_MM: f64 = 2.0;

/// The most text a paste reads as elements: a picture at its size cap, in base64, and the rest.
const MAX_PASTE_BYTES: usize = reportcraft_core::limits::MAX_IMAGE_BYTES / 3 * 4 + (1 << 20);

/// An element and the band it was copied from, or goes into (empty: not known).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Placed {
    pub(crate) band: String,
    pub(crate) element: Element,
}

/// Several elements as the system clipboard carries them; one alone is the element's own JSON.
#[derive(Serialize, Deserialize)]
struct Several {
    elements: Vec<Placed>,
}

/// The copied elements, each with the band it was last copied from or pasted into.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Clipboard {
    pub(crate) items: Vec<Placed>,
    /// The JSON given to the system clipboard when they were copied: the window hands it back
    /// with Ctrl+V.
    pub(crate) text: String,
}

/// The JSON the system clipboard gets for `items`.
fn text_of(items: &[Placed]) -> Option<String> {
    match items {
        [one] => serde_json::to_string(&one.element).ok(),
        several => serde_json::to_string(&Several { elements: several.to_vec() }).ok(),
    }
}

/// The elements read from pasted text: the JSON of one or several, within the size cap; `None`
/// for any other text.
pub(crate) fn elements_of(text: &str) -> Option<Vec<Placed>> {
    if text.len() > MAX_PASTE_BYTES || !text.trim_start().starts_with('{') {
        return None;
    }
    if let Ok(element) = serde_json::from_str(text) {
        return Some(vec![Placed { band: String::new(), element }]);
    }
    serde_json::from_str::<Several>(text).ok().map(|s| s.elements).filter(|e| !e.is_empty())
}

/// The bands `items` go into. Copied from one band, they all go into `target` (the band the person
/// is in) or back where they were; copied from several, each goes into its own. A band this report
/// doesn't have gives way to `target`, or the detail band.
fn destinations(report: &Report, items: &[Placed], target: Option<&str>) -> Vec<String> {
    let one_band = items.windows(2).all(|w| matches!(w, [a, b] if a.band == b.band));
    let exists = |band: &str| report.bands().iter().any(|(n, _)| n == band);
    items
        .iter()
        .map(|i| match target {
            Some(t) if one_band || !exists(&i.band) => t.to_owned(),
            _ if exists(&i.band) => i.band.clone(),
            _ => "detail".to_owned(),
        })
        .collect()
}

/// `items` placed in the bands `to`: moved right and down by [`PASTE_OFFSET_MM`] in the band they
/// came from (`beside`), and kept inside each band's height when they fit there. Those that go into
/// one band move together, so they stay lined up as they were. Elements too tall together for a
/// band they didn't come from keep their places there, and the answer's `true` asks for the band to
/// grow (a new report's bands have no height at all).
fn placed(report: &Report, items: &[Placed], to: Vec<String>, beside: bool) -> (Vec<Placed>, bool) {
    let mut out: Vec<Placed> = items
        .iter()
        .zip(to)
        .map(|(item, band)| {
            let mut element = item.element.clone();
            if beside && item.band == band {
                element.x_mm += PASTE_OFFSET_MM;
                element.y_mm += PASTE_OFFSET_MM;
            }
            Placed { band, element }
        })
        .collect();
    let mut grow = false;
    for (name, band) in report.bands() {
        let here = || out.iter().filter(|p| p.band == name).map(|p| &p.element);
        let top = here().map(|e| e.y_mm).fold(f64::INFINITY, f64::min);
        let bottom = here().map(|e| e.y_mm + e.height_mm.max(0.0)).fold(f64::NEG_INFINITY, f64::max);
        // Whole grid steps up, never past the band's top.
        let up = (((bottom - band.height_mm) / SNAP_MM - 1e-6).ceil() * SNAP_MM).min(top);
        let own = beside && items.iter().zip(&out).all(|(from, to)| to.band != name || from.band == name);
        if !own && bottom - top > band.height_mm {
            grow = true;
        } else if up > 0.0 {
            for p in out.iter_mut().filter(|p| p.band == name) {
                p.element.y_mm -= up;
            }
        }
    }
    (out, grow)
}

/// A step's name for one element, or for several.
fn step(count: usize, one: &'static str, several: &'static str) -> &'static str {
    if count > 1 { several } else { one }
}

impl Designer {
    /// The selected elements with their bands, in the order their bands draw them, so that copies
    /// overlap as the originals do.
    fn selected_elements(&self) -> Vec<Placed> {
        let mut selection = self.selection();
        selection.sort();
        selection.into_iter().filter_map(|(band, index)| self.element(&band, index).map(|element| Placed { band, element })).collect()
    }

    /// Copies the selected elements; the JSON for the system clipboard, `None` when nothing is
    /// selected.
    pub fn copy_selected(&mut self) -> Option<String> {
        let items = self.selected_elements();
        if items.is_empty() {
            return None;
        }
        let text = text_of(&items);
        self.status = if text.as_ref().is_some_and(|t| t.len() > MAX_PASTE_BYTES) {
            tl!("Copied, but too large to paste into another window").to_owned()
        } else if items.len() > 1 {
            tf!("{n} elements copied", n = items.len())
        } else {
            tl!("Element copied").to_owned()
        };
        self.clipboard = Some(Clipboard { items, text: text.clone().unwrap_or_default() });
        text
    }

    /// Copies the selected elements, then deletes them (one undo step, "Cut element").
    pub fn cut_selected(&mut self) -> Option<String> {
        let text = self.copy_selected()?;
        self.remove_selected(Some(step(self.selection().len(), "Cut element", "Cut elements"))).then_some(text)
    }

    /// Pastes `text` when it is elements' JSON, otherwise the copied elements: those of one band
    /// into the selected element's band, the selected band, or the band they were copied from;
    /// those of several bands each into its own.
    pub fn paste(&mut self, text: Option<&str>) {
        // The window hands over the system clipboard, which holds what was copied here too:
        // elements from elsewhere are pasted where they were written (they have no originals here
        // to step aside from), those copied here as the copied ones.
        let ours = |t: &&str| self.clipboard.as_ref().is_some_and(|c| c.text == *t);
        let from_text = text.filter(|t| !ours(t)).and_then(|t| elements_of(t).map(|items| (items, t.to_owned(), false)));
        let Some((items, text, beside)) = from_text.or_else(|| self.clipboard.clone().map(|c| (c.items, c.text, true))) else {
            self.status = tl!("Nothing to paste: copy an element first").to_owned();
            return;
        };
        let report = &self.session.report;
        let to = destinations(report, &items, self.paste_target().as_deref());
        let (items, grow) = placed(report, &items, to, beside);
        if self.add_copies(&items, grow, step(items.len(), "Paste element", "Paste elements")) {
            // The next paste steps on from these copies.
            self.clipboard = Some(Clipboard { items, text });
        }
    }

    /// Adds a copy of each selected element beside it, in its band ("Duplicate element"); the
    /// clipboard keeps what it held.
    pub fn duplicate_selected(&mut self) {
        let items = self.selected_elements();
        if items.is_empty() {
            return;
        }
        let to = items.iter().map(|i| i.band.clone()).collect();
        let (items, grow) = placed(&self.session.report, &items, to, true);
        self.add_copies(&items, grow, step(items.len(), "Duplicate element", "Duplicate elements"));
    }

    /// The band a paste goes into: the selected element's, or the selected band.
    fn paste_target(&self) -> Option<String> {
        self.selected.as_ref().map(|(b, _)| b.clone()).or_else(|| self.selected_band.clone())
    }

    /// Adds the elements to their bands, made high enough for them with `grow`, and selects them;
    /// `false` (the reason in the status line) when the report can't hold them.
    fn add_copies(&mut self, items: &[Placed], grow: bool, step: &str) -> bool {
        let Some(r) = self.run_as("report.addElements", json!({"elements": items, "grow_bands": grow}), Some(step)) else { return false };
        let place = |p: &Json| Some((p["band"].as_str()?.to_owned(), usize::try_from(p["index"].as_u64()?).ok()?));
        self.select(r["elements"].as_array().into_iter().flatten().filter_map(place).collect());
        true
    }
}
