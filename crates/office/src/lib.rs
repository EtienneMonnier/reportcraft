//! ReportCraft Office writers (L4): a laid-out `Document` to XLSX (`rust_xlsxwriter`) and DOCX
//! (`docx-rs`). Both read the document's lines of text: items whose tops line up form a line.
//! XLSX keeps numbers and dates typed with their number format and reads best from a continuous
//! layout (`reportcraft_layout::render_continuous`); DOCX keeps the pages, placing each line at
//! its height and each item on a tab stop at its position. Pictures and barcodes are placed in
//! both (in XLSX, over the cells of their row). XLSX makes a native chart of each chart, from its
//! totals written on a sheet of their own, and leaves lines and boxes out; the writers say how
//! many drawn items they left out.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod docx;
mod pictures;
mod png;
mod xlsx;

pub use docx::to_docx;
pub use xlsx::{table_to_xlsx, to_xlsx};

use reportcraft_layout::Item;

/// A written file and what it couldn't hold.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub bytes: Vec<u8>,
    pub warnings: Vec<String>,
}

/// Items whose tops are this close (in millimetres) are on one line.
const SAME_LINE_MM: f64 = 0.25;

pub(crate) fn mm_to_points(mm: f64) -> f64 {
    mm * 72.0 / 25.4
}

/// One page's text items as lines, and how many drawn items it has.
pub(crate) fn page_lines<'a>(items: impl IntoIterator<Item = &'a Item>) -> (Vec<Vec<&'a Item>>, usize) {
    let (drawn, text): (Vec<&Item>, Vec<&Item>) = items.into_iter().partition(|it| it.shape.is_some());
    let skipped = drawn.len();
    let mut text: Vec<&Item> = text.into_iter().filter(|it| !it.text.is_empty()).collect();
    text.sort_by(|a, b| a.y_mm.total_cmp(&b.y_mm).then(a.x_mm.total_cmp(&b.x_mm)));
    let mut lines: Vec<Vec<&Item>> = Vec::new();
    let mut top = f64::NEG_INFINITY;
    for it in text {
        match lines.last_mut() {
            Some(line) if it.y_mm - top <= SAME_LINE_MM => line.push(it),
            _ => {
                top = it.y_mm;
                lines.push(vec![it]);
            }
        }
    }
    for line in &mut lines {
        line.sort_by(|a, b| a.x_mm.total_cmp(&b.x_mm));
    }
    (lines, skipped)
}

pub(crate) fn skipped_warning(skipped: usize, format: &str) -> Vec<String> {
    if skipped == 0 {
        Vec::new()
    } else {
        vec![format!("{skipped} line(s), box(es), barcode(s) or picture(s) are not written to {format} (not supported yet, or a damaged picture)")]
    }
}
