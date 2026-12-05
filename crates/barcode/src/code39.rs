//! Code 39 (ISO/IEC 16388): capitals, digits and `- . $ / + %` and space, each character five
//! bars and four spaces of which three are wide, between `*` start and stop characters.

use crate::Symbol;

/// The characters and their patterns: bars and spaces from the left, a 1 for a wide one.
const TABLE: [(u8, u16); 44] = [
    (b'0', 0b000110100),
    (b'1', 0b100100001),
    (b'2', 0b001100001),
    (b'3', 0b101100000),
    (b'4', 0b000110001),
    (b'5', 0b100110000),
    (b'6', 0b001110000),
    (b'7', 0b000100101),
    (b'8', 0b100100100),
    (b'9', 0b001100100),
    (b'A', 0b100001001),
    (b'B', 0b001001001),
    (b'C', 0b101001000),
    (b'D', 0b000011001),
    (b'E', 0b100011000),
    (b'F', 0b001011000),
    (b'G', 0b000001101),
    (b'H', 0b100001100),
    (b'I', 0b001001100),
    (b'J', 0b000011100),
    (b'K', 0b100000011),
    (b'L', 0b001000011),
    (b'M', 0b101000010),
    (b'N', 0b000010011),
    (b'O', 0b100010010),
    (b'P', 0b001010010),
    (b'Q', 0b000000111),
    (b'R', 0b100000110),
    (b'S', 0b001000110),
    (b'T', 0b000010110),
    (b'U', 0b110000001),
    (b'V', 0b011000001),
    (b'W', 0b111000000),
    (b'X', 0b010010001),
    (b'Y', 0b110010000),
    (b'Z', 0b011010000),
    (b'-', 0b010000101),
    (b'.', 0b110000100),
    (b' ', 0b011000100),
    (b'$', 0b010101000),
    (b'/', 0b010100010),
    (b'+', 0b010001010),
    (b'%', 0b000101010),
    (b'*', 0b010010100),
];

/// A wide bar or space is this many modules (the standard allows 2 to 3).
const WIDE: u8 = 3;

/// Longest value accepted.
const MAX_CHARS: usize = 80;

fn pattern(c: u8) -> Option<u16> {
    TABLE.iter().find(|(k, _)| *k == c).map(|(_, p)| *p)
}

/// The modulo 43 check character of a valid value: the sum of its characters' places in the
/// table, modulo 43.
fn check_character(value: &str) -> u8 {
    let sum: usize = value.bytes().filter_map(|c| TABLE.iter().position(|(k, _)| *k == c)).sum();
    TABLE.get(sum % 43).map_or(b'0', |(k, _)| *k)
}

/// `value` between start and stop, with its modulo 43 check character after it when `check`
/// (printed under the bars too, as Odoo's reportlab prints it).
pub fn encode(value: &str, check: bool) -> Result<Symbol, String> {
    let t = value.trim();
    if t.is_empty() {
        return Err("a Code 39 needs a value".into());
    }
    if t.len() > MAX_CHARS {
        return Err(format!("too long for a Code 39: at most {MAX_CHARS} characters"));
    }
    if t.bytes().any(|c| c == b'*' || pattern(c).is_none()) {
        return Err("Code 39 holds capitals, digits, space and - . $ / + % only".into());
    }
    let mut text = t.to_owned();
    if check {
        text.push(char::from(check_character(t)));
    }
    let mut widths = Vec::with_capacity((text.len() + 2) * 10);
    for c in std::iter::once(b'*').chain(text.bytes()).chain(std::iter::once(b'*')) {
        let p = pattern(c).unwrap_or(0);
        if !widths.is_empty() {
            // The narrow space between two characters.
            widths.push(1);
        }
        widths.extend((0..9).rev().map(|bit| if p >> bit & 1 == 1 { WIDE } else { 1 }));
    }
    let mut modules = Vec::new();
    crate::widths_to_modules(widths, &mut modules);
    Ok(Symbol { columns: modules.len(), rows: 1, quiet: 10, modules, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_character_has_three_wide_elements() {
        for (c, p) in TABLE {
            assert_eq!(p.count_ones(), 3, "{}", char::from(c));
        }
    }

    #[test]
    fn encodes_between_start_and_stop() {
        let s = encode("A-1", false).unwrap();
        // Five characters with the start and stop, each 6 narrow and 3 wide elements, and 4 gaps.
        assert_eq!(s.columns, 5 * (6 + 3 * usize::from(WIDE)) + 4);
        assert_eq!(s.text, "A-1");
        assert!(encode("a-1", false).is_err(), "no lower case");
        assert!(encode("A*1", false).is_err(), "the star is only start and stop");
        assert!(encode("", false).is_err());
    }

    #[test]
    fn the_check_character_is_the_sum_modulo_43() {
        // CODE 39 sums to 12+24+13+14+38+3+9 = 113, and 113 mod 43 = 27: R.
        assert_eq!(check_character("CODE 39"), b'R');
        let s = encode("CODE 39", true).unwrap();
        assert_eq!(s.text, "CODE 39R");
        assert_eq!(s.columns, encode("CODE 39R", false).unwrap().columns);
        assert_eq!(s.modules, encode("CODE 39R", false).unwrap().modules);
        // As Odoo's reportlab computes it (`Standard39(value).encoded`).
        for (value, check) in [("A-1", b'4'), ("RENT-0042", b'6'), ("HELLO WORLD", b'.'), ("12345", b'F'), ("LOT 2026/07+$", b'Y')] {
            assert_eq!(char::from(check_character(value)), char::from(check), "{value}");
        }
        // A sum that is a multiple of 43 gives 0; `%` (42) alone gives `%`.
        assert_eq!(check_character("%"), b'%');
        assert_eq!(check_character("%1"), b'0');
    }
}
