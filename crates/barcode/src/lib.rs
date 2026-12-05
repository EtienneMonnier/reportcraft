//! ReportCraft barcodes (L0): Code 128, Code 39, EAN-13, EAN-8, UPC-A, UPC-E and QR code encoders, written
//! from the public standards (ISO/IEC 15417, ISO/IEC 16388, ISO/IEC 15420, ISO/IEC 18004). No dependencies on other ReportCraft
//! crates, no I/O, wasm-safe. An encoder turns a value into a grid of dark and light modules;
//! drawing it at a size is the writers' job.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod code128;
mod code39;
mod ean;
mod qr;

use serde::{Deserialize, Serialize};

/// The kinds of barcode ReportCraft draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Symbology {
    /// Any printable ASCII text (shipping labels, item codes).
    #[default]
    Code128,
    /// 12 digits (the check digit is added) or 13 (the check digit is verified).
    Ean13,
    /// Any text, UTF-8, up to 2,953 bytes at level L.
    Qr,
    /// 7 digits (the check digit is added) or 8 (it is verified): small packages.
    Ean8,
    /// 11 digits (the check digit is added) or 12 (it is verified): North American retail.
    UpcA,
    /// Capitals, digits, space and `- . $ / + %` (industrial and asset labels).
    Code39,
    /// 6 digits (number system 0), 7 (number system 0 or 1 first) or 8 (with the check digit,
    /// verified): an UPC-A with its zeros left out, for small packages.
    UpcE,
}

impl Symbology {
    /// One-dimensional: bars that take the box's full height.
    pub fn is_linear(self) -> bool {
        !matches!(self, Symbology::Qr)
    }
}

/// QR error correction: the share of the symbol that may be damaged and still read
/// (about 7 %, 15 %, 25 %, 30 %).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EcLevel {
    L,
    #[default]
    M,
    Q,
    H,
}

/// An encoded symbol: `rows` × `columns` modules, row-major, `true` for dark. A linear barcode has
/// one row. `quiet` light modules must surround it to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub columns: usize,
    pub rows: usize,
    pub quiet: usize,
    pub modules: Vec<bool>,
    /// The text printed under a linear barcode (with an EAN-13's check digit).
    pub text: String,
}

/// The narrowest module (bar or square) most printers and scanners handle, in millimetres:
/// about 3 dots of a 203–300 dpi thermal or laser printer.
pub const MIN_MODULE_MM: f64 = 0.25;

/// The height of the text printed under a linear barcode, in millimetres.
pub const TEXT_MM: f64 = 3.5;

/// The height the bars of a barcode `height` mm tall take: less the text under a linear code
/// that shows it, when there is room for both.
pub fn bars_height(linear: bool, show_text: bool, height: f64) -> f64 {
    if linear && show_text && height >= 2.0 * TEXT_MM { height - TEXT_MM } else { height }
}

impl Symbol {
    /// The width of one module when the symbol is drawn in a `width` × `height` mm box, as the
    /// writers draw it: a linear code spreads its modules and quiet zone across the width, a
    /// matrix code fits a square.
    pub fn module_mm(&self, width: f64, height: f64) -> f64 {
        let span = (self.columns + 2 * self.quiet) as f64;
        if self.rows <= 1 { width / span } else { width.min(height) / ((self.rows + 2 * self.quiet) as f64).max(span) }
    }

    pub fn is_dark(&self, row: usize, column: usize) -> bool {
        column < self.columns && self.modules.get(row * self.columns + column).copied().unwrap_or(false)
    }

    /// The modules as `0`/`1` text, one line per row.
    pub fn to_text(&self) -> String {
        self.modules
            .chunks(self.columns.max(1))
            .map(|r| r.iter().map(|&d| if d { '1' } else { '0' }).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Encodes `value`, or says why it can't be.
pub fn encode(symbology: Symbology, value: &str, ec: EcLevel) -> Result<Symbol, String> {
    encode_with(symbology, value, ec, false)
}

/// `encode`, with Code 39's optional modulo 43 check character when `check` (the other
/// symbologies have a check digit of their own or none, and ignore it).
pub fn encode_with(symbology: Symbology, value: &str, ec: EcLevel, check: bool) -> Result<Symbol, String> {
    match symbology {
        Symbology::Code128 => code128::encode(value),
        Symbology::Ean13 => ean::encode(value),
        Symbology::Qr => qr::encode(value.as_bytes(), ec),
        Symbology::Ean8 => ean::encode_ean8(value),
        Symbology::UpcA => ean::encode_upc_a(value),
        Symbology::Code39 => code39::encode(value, check),
        Symbology::UpcE => ean::encode_upc_e(value),
    }
}

/// Bars and spaces given as module widths, starting with a bar, to modules.
fn widths_to_modules(widths: impl IntoIterator<Item = u8>, out: &mut Vec<bool>) {
    let mut dark = true;
    for w in widths {
        out.extend(std::iter::repeat_n(dark, usize::from(w)));
        dark = !dark;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbologies_read_from_json() {
        let s: Symbology = serde_json::from_str("\"ean13\"").unwrap();
        assert_eq!(s, Symbology::Ean13);
        let e: EcLevel = serde_json::from_str("\"H\"").unwrap();
        assert_eq!(e, EcLevel::H);
        assert!(Symbology::Code128.is_linear() && !Symbology::Qr.is_linear());
        for (name, s) in [("ean8", Symbology::Ean8), ("upc_a", Symbology::UpcA), ("code39", Symbology::Code39), ("upc_e", Symbology::UpcE)] {
            assert_eq!(serde_json::from_str::<Symbology>(&format!("\"{name}\"")).unwrap(), s);
            assert!(s.is_linear());
        }
    }
}
