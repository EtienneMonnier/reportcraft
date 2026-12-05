//! EAN-13, EAN-8, UPC-A and UPC-E (ISO/IEC 15420): digits plus a check digit. In an EAN-13 the
//! first digit is carried by the parity pattern of the next six; an UPC-A is an EAN-13 whose first
//! digit is 0; an EAN-8 has four digits on each side, all in sets A and C; an UPC-E is an UPC-A
//! with its zeros left out, six digits whose parities carry the number system and check digit.

use crate::Symbol;

/// Left-hand odd-parity (set A) patterns of digits 0 to 9; a 1 is a dark module.
const SET_A: [u8; 10] = [0b0001101, 0b0011001, 0b0010011, 0b0111101, 0b0100011, 0b0110001, 0b0101111, 0b0111011, 0b0110111, 0b0001011];

/// Which of the six left-hand digits use even parity (set B), by first digit; bit 5 is the
/// leftmost of the six.
const PARITY: [u8; 10] = [0b000000, 0b001011, 0b001101, 0b001110, 0b010011, 0b011001, 0b011100, 0b010101, 0b010110, 0b011010];

/// The check digit of the data digits: weights 3 and 1 from the right, up to the next multiple
/// of 10.
fn check_digit(digits: &[u8]) -> u8 {
    let sum: u32 = digits.iter().rev().enumerate().map(|(i, &d)| u32::from(d) * if i % 2 == 0 { 3 } else { 1 }).sum();
    u8::try_from((10 - sum % 10) % 10).unwrap_or(0)
}

/// `value`'s digits with the check digit: added after `data` digits, or verified when given.
fn with_check(value: &str, data: usize, name: &str) -> Result<Vec<u8>, String> {
    let t = value.trim();
    if !(t.len() == data || t.len() == data + 1) || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("{name} needs {data} or {} digits", data + 1));
    }
    let mut digits: Vec<u8> = t.bytes().map(|b| b - b'0').collect();
    let check = check_digit(digits.get(..data).unwrap_or_default());
    match digits.get(data) {
        Some(&given) if given != check => return Err(format!("{name} check digit should be {check}, not {given}")),
        Some(_) => {}
        None => digits.push(check),
    }
    Ok(digits)
}

/// An EAN-8: 7 digits (the check digit is added) or 8 (it is verified).
pub fn encode_ean8(value: &str) -> Result<Symbol, String> {
    let digits = with_check(value, 7, "EAN-8")?;
    let mut modules = Vec::with_capacity(67);
    modules.extend([true, false, true]);
    for &d in digits.iter().take(4) {
        push_bits(SET_A.get(usize::from(d)).copied().unwrap_or(0), &mut modules);
    }
    modules.extend([false, true, false, true, false]);
    for &d in digits.iter().skip(4) {
        push_bits(!SET_A.get(usize::from(d)).copied().unwrap_or(0) & 0x7F, &mut modules);
    }
    modules.extend([true, false, true]);
    let text = digits.iter().map(|d| char::from(b'0' + d)).collect();
    Ok(Symbol { columns: modules.len(), rows: 1, quiet: 7, modules, text })
}

/// An UPC-A: 11 digits (the check digit is added) or 12 (it is verified), drawn as the EAN-13
/// that starts with 0.
pub fn encode_upc_a(value: &str) -> Result<Symbol, String> {
    let digits = with_check(value, 11, "UPC-A")?;
    let text: String = digits.iter().map(|d| char::from(b'0' + d)).collect();
    let mut symbol = encode(&format!("0{text}"))?;
    symbol.text = text;
    symbol.quiet = 9;
    Ok(symbol)
}

/// An UPC-E: 6 digits (number system 0), 7 (number system 0 or 1 first) or 8 (with the check
/// digit, verified). The check digit is the UPC-A's the six digits stand for.
pub fn encode_upc_e(value: &str) -> Result<Symbol, String> {
    let t = value.trim();
    if !(6..=8).contains(&t.len()) || !t.bytes().all(|b| b.is_ascii_digit()) {
        return Err("UPC-E needs 6, 7 or 8 digits".into());
    }
    let mut digits: Vec<u8> = t.bytes().map(|b| b - b'0').collect();
    if digits.len() == 6 {
        digits.insert(0, 0);
    }
    let (system, six) = match digits.split_first() {
        Some((&system @ (0 | 1), rest)) => (system, rest.get(..6).unwrap_or_default().to_vec()),
        _ => return Err("UPC-E number system must be 0 or 1".into()),
    };
    let upc_a = expand(system, &six);
    let check = check_digit(&upc_a);
    match digits.get(7) {
        Some(&given) if given != check => return Err(format!("UPC-E check digit should be {check}, not {given}")),
        _ => {}
    }
    // Which digits are in set B (even parity): EAN-13's pattern for the check digit, the other
    // way round for number system 0.
    let pattern = PARITY.get(usize::from(check)).copied().unwrap_or(0);
    let even = if system == 0 { !pattern & 0x3F } else { pattern };
    let mut modules = Vec::with_capacity(51);
    modules.extend([true, false, true]);
    for (i, &d) in six.iter().enumerate() {
        let a = SET_A.get(usize::from(d)).copied().unwrap_or(0);
        push_bits(if even >> (5 - i) & 1 == 1 { (!a & 0x7F).reverse_bits() >> 1 } else { a }, &mut modules);
    }
    modules.extend([false, true, false, true, false, true]);
    let text = std::iter::once(system).chain(six).chain(std::iter::once(check)).map(|d| char::from(b'0' + d)).collect();
    Ok(Symbol { columns: modules.len(), rows: 1, quiet: 9, modules, text })
}

/// The 11 data digits of the UPC-A an UPC-E's six digits stand for: the last says where the
/// manufacturer's number ends and the zeros go.
fn expand(system: u8, six: &[u8]) -> Vec<u8> {
    let d = |i: usize| six.get(i).copied().unwrap_or(0);
    let mut out = vec![system];
    match d(5) {
        last @ 0..=2 => out.extend([d(0), d(1), last, 0, 0, 0, 0, d(2), d(3), d(4)]),
        3 => out.extend([d(0), d(1), d(2), 0, 0, 0, 0, 0, d(3), d(4)]),
        4 => out.extend([d(0), d(1), d(2), d(3), 0, 0, 0, 0, 0, d(4)]),
        last => out.extend([d(0), d(1), d(2), d(3), d(4), 0, 0, 0, 0, last]),
    }
    out
}

fn push_bits(pattern: u8, out: &mut Vec<bool>) {
    out.extend((0..7).rev().map(|bit| pattern >> bit & 1 == 1));
}

pub fn encode(value: &str) -> Result<Symbol, String> {
    let digits = with_check(value, 12, "EAN-13")?;
    let first = usize::from(digits.first().copied().unwrap_or(0));
    let parity = PARITY.get(first).copied().unwrap_or(0);
    let mut modules = Vec::with_capacity(95);
    modules.extend([true, false, true]);
    for (i, &d) in digits.iter().skip(1).take(6).enumerate() {
        let a = SET_A.get(usize::from(d)).copied().unwrap_or(0);
        // Set B is set C (the right-hand complement) read backwards.
        let even = parity >> (5 - i) & 1 == 1;
        push_bits(if even { (!a & 0x7F).reverse_bits() >> 1 } else { a }, &mut modules);
    }
    modules.extend([false, true, false, true, false]);
    for &d in digits.iter().skip(7) {
        push_bits(!SET_A.get(usize::from(d)).copied().unwrap_or(0) & 0x7F, &mut modules);
    }
    modules.extend([true, false, true]);
    let text = digits.iter().map(|d| char::from(b'0' + d)).collect();
    Ok(Symbol { columns: modules.len(), rows: 1, quiet: 11, modules, text })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_or_checks_the_check_digit() {
        assert_eq!(encode("400638133393").unwrap().text, "4006381333931");
        assert_eq!(encode("4006381333931").unwrap().columns, 95);
        assert!(encode("4006381333932").unwrap_err().contains("should be 1"));
        assert!(encode("40063813339").is_err());
        assert!(encode("40063813339x").is_err());
    }

    #[test]
    fn ean8_and_upc_a_add_or_check_the_check_digit() {
        // Published examples: EAN-8 9638507(4), UPC-A 03600029145(2).
        assert_eq!(encode_ean8("9638507").unwrap().text, "96385074");
        assert_eq!(encode_ean8("96385074").unwrap().columns, 67);
        assert!(encode_ean8("96385075").unwrap_err().contains("should be 4"));
        assert!(encode_ean8("963850").is_err());
        let upc = encode_upc_a("03600029145").unwrap();
        assert_eq!(upc.text, "036000291452");
        assert_eq!(upc.columns, 95);
        assert_eq!(upc.modules, encode("0036000291452").unwrap().modules, "an EAN-13 starting with 0");
        assert!(encode_upc_a("036000291453").is_err());
    }

    #[test]
    fn upc_e_expands_to_its_upc_a_for_the_check_digit() {
        // 0 123456 5 stands for UPC-A 0 12345 0000 6 (5); 0 425261 4 for 0 421 0000 526 (4).
        assert_eq!(encode_upc_e("123456").unwrap().text, "01234565");
        assert_eq!(encode_upc_e("0425261").unwrap().text, "04252614");
        assert_eq!(expand(0, &[1, 2, 3, 4, 5, 0]), [0, 1, 2, 0, 0, 0, 0, 0, 3, 4, 5]);
        assert_eq!(expand(1, &[1, 2, 3, 4, 5, 3]), [1, 1, 2, 3, 0, 0, 0, 0, 0, 4, 5]);
        assert_eq!(expand(0, &[1, 2, 3, 4, 5, 4]), [0, 1, 2, 3, 4, 0, 0, 0, 0, 0, 5]);
        let symbol = encode_upc_e("01234565").unwrap();
        assert_eq!(symbol.columns, 51);
        // Number system 0, check digit 5: parities EOOEEO, so the first digit (1) is in set B.
        let first: String = symbol.modules[3..10].iter().map(|&m| if m { '1' } else { '0' }).collect();
        assert_eq!(first, "0110011");
        assert!(encode_upc_e("01234566").unwrap_err().contains("should be 5"));
        assert!(encode_upc_e("21234565").unwrap_err().contains("number system"));
        assert!(encode_upc_e("12345").is_err());
        assert!(encode_upc_e("12345x").is_err());
    }

    #[test]
    fn set_b_is_set_c_reversed() {
        // Digit 0: set A 0001101, set C 1110010, set B 0100111.
        let a = SET_A[0];
        assert_eq!((!a & 0x7F).reverse_bits() >> 1, 0b0100111);
    }
}
