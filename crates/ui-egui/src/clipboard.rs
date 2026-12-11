//! Cut, copy, paste and duplicate the selected element (Edit menu, Ctrl+X, Ctrl+C, Ctrl+V,
//! Ctrl+D). The designer keeps the copied element; it also goes to the system clipboard as JSON,
//! so it can be pasted into another designer window, and a paste whose text is an element's JSON
//! pastes that element. Pasting adds the element with `report.addElement`, one undo step.

use reportcraft_model::{Element, Report};
use serde_json::json;

use crate::Designer;
use crate::canvas::{SNAP_MM, snap};

/// How far a paste into the band it was copied from moves the copy, right and down (mm), so that
/// it doesn't hide the original.
pub(crate) const PASTE_OFFSET_MM: f64 = 2.0;

/// The most text a paste reads as an element: a picture at its size cap, in base64, and the rest.
const MAX_PASTE_BYTES: usize = reportcraft_core::limits::MAX_IMAGE_BYTES / 3 * 4 + (1 << 20);

/// The copied element and the band it was last copied from or pasted into.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Clipboard {
    pub(crate) band: String,
    pub(crate) element: Element,
    /// The JSON given to the system clipboard when it was copied: the window hands it back with
    /// Ctrl+V.
    pub(crate) text: String,
}

/// An element read from pasted text: its JSON, within the size cap; `None` for any other text.
pub(crate) fn element_of(text: &str) -> Option<Element> {
    if text.len() > MAX_PASTE_BYTES || !text.trim_start().starts_with('{') {
        return None;
    }
    serde_json::from_str(text).ok()
}

/// Where a pasted element goes in `to`: moved right and down by [`PASTE_OFFSET_MM`] when pasted
/// into the band it came from, and kept inside the band's height when it fits there.
pub(crate) fn placed(report: &Report, from: &str, to: &str, mut el: Element) -> Element {
    if from == to {
        el.x_mm = snap(el.x_mm + PASTE_OFFSET_MM);
        el.y_mm = snap(el.y_mm + PASTE_OFFSET_MM);
    }
    if let Some((_, band)) = report.bands().into_iter().find(|(n, _)| n == to) {
        let room = band.height_mm - el.height_mm.max(0.0);
        if el.y_mm > room {
            el.y_mm = ((room / SNAP_MM).floor() * SNAP_MM).max(0.0);
        }
    }
    el
}

impl Designer {
    /// The selected element, with its band.
    fn selected_element(&self) -> Option<(String, Element)> {
        let (band, index) = self.selected.as_ref()?;
        self.element(band, *index).map(|el| (band.clone(), el))
    }

    /// Copies the selected element; the JSON for the system clipboard, `None` when nothing is
    /// selected.
    pub fn copy_selected(&mut self) -> Option<String> {
        let (band, element) = self.selected_element()?;
        let text = serde_json::to_string(&element).ok();
        self.clipboard = Some(Clipboard { band, element, text: text.clone().unwrap_or_default() });
        self.status = tl!("Element copied").to_owned();
        text
    }

    /// Copies the selected element, then deletes it (one undo step, "Cut element").
    pub fn cut_selected(&mut self) -> Option<String> {
        let text = self.copy_selected()?;
        let (band, index) = self.selected.take()?;
        if self.run_as("report.removeElement", json!({"band": band, "index": index}), Some("Cut element")).is_none() {
            self.selected = Some((band, index));
            return None;
        }
        Some(text)
    }

    /// Pastes `text` when it is an element's JSON, otherwise the copied element, into the selected
    /// element's band, the selected band, or the band it was copied from.
    pub fn paste(&mut self, text: Option<&str>) {
        // The window hands over the system clipboard, which holds what was copied here too: an
        // element from elsewhere is pasted where it was written (it has no original here to
        // step aside from), the one copied here as the copied one.
        let ours = |t: &&str| self.clipboard.as_ref().is_some_and(|c| c.text == *t);
        let from_text = text.filter(|t| !ours(t)).and_then(element_of);
        let Some((from, element, text)) = (match from_text {
            Some(element) => Some((String::new(), element, text.unwrap_or_default().to_owned())),
            None => self.clipboard.clone().map(|c| (c.band, c.element, c.text)),
        }) else {
            self.status = tl!("Nothing to paste: copy an element first").to_owned();
            return;
        };
        let to = self.paste_target().unwrap_or_else(|| from.clone());
        let element = placed(&self.session.report, &from, &to, element);
        if self.add_copy(&to, element.clone(), "Paste element") {
            // The next paste steps on from this copy.
            self.clipboard = Some(Clipboard { band: to, element, text });
        }
    }

    /// Adds a copy of the selected element beside it, in its band ("Duplicate element"); the
    /// clipboard keeps what it held.
    pub fn duplicate_selected(&mut self) {
        let Some((band, element)) = self.selected_element() else { return };
        let element = placed(&self.session.report, &band, &band, element);
        self.add_copy(&band, element, "Duplicate element");
    }

    /// The band a paste goes into: the selected element's, or the selected band.
    fn paste_target(&self) -> Option<String> {
        self.selected.as_ref().map(|(b, _)| b.clone()).or_else(|| self.selected_band.clone())
    }

    /// Adds the element to the band and selects it; `false` (the reason in the status line) when
    /// the report can't hold it.
    fn add_copy(&mut self, band: &str, element: Element, step: &str) -> bool {
        let Some(r) = self.run_as("report.addElement", json!({"band": band, "element": element}), Some(step)) else { return false };
        let index = r["index"].as_u64().and_then(|i| usize::try_from(i).ok()).unwrap_or(0);
        self.selected = Some((band.to_owned(), index));
        self.selected_band = None;
        true
    }
}
