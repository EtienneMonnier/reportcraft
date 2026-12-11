//! PDF writer contracts. They need a font file: a craft-fonts checkout (`CRAFT_FONTS_DIR`, as in
//! CI), `REPORTCRAFT_FONT`, or a common system font. Without one they are skipped locally and
//! fail on CI (`CI` set), so the gate can't pass without running them.

use reportcraft_core::{Cancel, Error};
use reportcraft_layout::{Document, Item, Page, Shape};
use reportcraft_model::{Align, TextStyle};
use reportcraft_pdf::{Fonts, to_pdf};

fn fonts() -> Option<Fonts> {
    match Fonts::find() {
        Ok(f) => Some(f),
        Err(e) if std::env::var_os("CI").is_some() => panic!("no font on CI: {e}"),
        Err(e) => {
            eprintln!("skipped: {e}");
            None
        }
    }
}

fn text(x: f64, y: f64, text: &str, align: Align, bold: bool) -> Item {
    Item {
        x_mm: x,
        y_mm: y,
        width_mm: 60.0,
        height_mm: 5.0,
        style: TextStyle { size_pt: 10.0, bold, align, background: None, color: None },
        text: text.into(),
        shape: None,
        cell: None,
        pick: None,
        chart: None,
        angle: None,
    }
}

fn shape(shape: Shape) -> Item {
    Item {
        x_mm: 10.0,
        y_mm: 50.0,
        width_mm: 40.0,
        height_mm: 10.0,
        style: TextStyle::default(),
        text: String::new(),
        shape: Some(shape),
        cell: None,
        pick: None,
        chart: None,
        angle: None,
    }
}

fn doc(pages: usize) -> Document {
    let page = Page {
        items: vec![
            text(10.0, 10.0, "Échafaudage roulant", Align::Left, true),
            text(10.0, 20.0, "14\u{202f}287,50\u{a0}€", Align::Right, false),
            text(10.0, 30.0, "line\nbreak", Align::Center, false),
            shape(Shape::Line { thickness_mm: 0.3, color: "#000".into() }),
            shape(Shape::Rect { border_mm: 0.2, border_color: "#333333".into(), fill: Some("#eeeeee".into()) }),
            shape(Shape::Rect { border_mm: 0.2, border_color: "not a colour".into(), fill: None }),
            shape(Shape::Barcode { columns: 3, rows: 1, quiet: 1, modules: "101".into() }),
            shape(Shape::Barcode { columns: 3, rows: 1, quiet: 1, modules: "10".into() }),
        ],
    };
    Document {
        title: "Test".into(),
        width_mm: 210.0,
        height_mm: 297.0,
        margin_mm: 15.0,
        pages: vec![page; pages],
        warnings: Vec::new(),
        locale: String::new(),
    }
}

#[test]
fn writes_one_pdf_page_per_page_reproducibly() {
    let Some(fonts) = fonts() else { return };
    let pdf = to_pdf(&doc(3), &fonts, "ReportCraft test", &Cancel::default()).unwrap();
    assert!(pdf.bytes.starts_with(b"%PDF-"));
    let body = String::from_utf8_lossy(&pdf.bytes);
    assert!(body.contains("/Count 3"), "three pages");
    assert!(body.contains("/FontFile2") || body.contains("/FontFile3"), "the font is embedded");
    assert!(body.contains("/ToUnicode"), "text can be copied back out");
    // No clock, no random ids: the same document gives the same file.
    let again = to_pdf(&doc(3), &fonts, "ReportCraft test", &Cancel::default()).unwrap();
    assert_eq!(pdf.bytes, again.bytes);
    if fonts.bold.is_some() {
        assert!(pdf.warnings.is_empty(), "{:?}", pdf.warnings);
    }
}

#[test]
fn a_turned_text_is_drawn_turned_and_a_whole_turn_or_no_number_is_level() {
    let Some(fonts) = fonts() else { return };
    let page = |angle| {
        let mut name = text(10.0, 40.0, "2026-10-01", Align::Right, false);
        name.angle = angle;
        Document {
            title: "Test".into(),
            width_mm: 210.0,
            height_mm: 297.0,
            margin_mm: 15.0,
            pages: vec![Page { items: vec![name] }],
            warnings: Vec::new(),
            locale: String::new(),
        }
    };
    let pdf = |angle| to_pdf(&page(angle), &fonts, "ReportCraft test", &Cancel::default()).unwrap().bytes;
    // The same document gives the same file: a different file is the turn's doing.
    let level = pdf(None);
    assert_ne!(pdf(Some(45.0)), level, "the turn changes the page");
    for angle in [0.0, 360.0, -720.0, f64::NAN, f64::INFINITY] {
        assert_eq!(pdf(Some(angle)), level, "{angle}");
    }
}

#[test]
fn reports_characters_the_font_lacks() {
    let Some(fonts) = fonts() else { return };
    let mut d = doc(1);
    // A private-use code point no general-purpose font draws.
    d.pages[0].items.push(text(10.0, 40.0, "\u{f8ff}\u{e000}", Align::Left, false));
    let pdf = to_pdf(&d, &fonts, "t", &Cancel::default()).unwrap();
    assert!(pdf.warnings.iter().any(|w| w.contains("no glyph")), "{:?}", pdf.warnings);
}

#[test]
fn stops_when_cancelled() {
    let Some(fonts) = fonts() else { return };
    let cancel = Cancel::default();
    cancel.cancel();
    let big = doc(200);
    assert!(matches!(to_pdf(&big, &fonts, "t", &cancel), Err(Error::Cancelled(_))));
}

#[test]
fn refuses_a_file_that_is_not_a_font() {
    let fonts = Fonts::from_bytes(b"not a font".to_vec(), None);
    let err = to_pdf(&doc(1), &fonts, "t", &Cancel::default()).unwrap_err();
    assert!(matches!(&err, Error::Unsupported(m) if m.contains("regular font")), "{err}");
}

#[test]
fn a_page_size_of_zero_is_an_error_not_a_crash() {
    let Some(fonts) = fonts() else { return };
    let mut d = doc(1);
    d.width_mm = 0.0;
    assert!(matches!(to_pdf(&d, &fonts, "t", &Cancel::default()), Err(Error::Invalid(_))));
}

fn picture(bytes: &[u8]) -> Shape {
    let p = reportcraft_core::image::Picture::read(bytes).unwrap();
    Shape::Image { format: p.format, width_px: p.width_px, height_px: p.height_px, data: p.data }
}

#[test]
fn draws_pictures_once_however_many_pages_show_them() {
    let Some(fonts) = fonts() else { return };
    // Opaque, so no soft mask (another image object) comes with it.
    let rgba = reportcraft_layout::pixels::Rgba { width: 2, height: 2, pixels: [200, 200, 200, 255].repeat(4) };
    let logo = picture(&reportcraft_layout::pixels::encode_png(&rgba).unwrap());
    let jpeg = picture(include_bytes!("../../layout/tests/pictures/red-blue-4x2.jpg"));
    let webp = picture(include_bytes!("../../layout/tests/pictures/red-blue-4x2.webp"));
    let mut d = doc(3);
    for page in &mut d.pages {
        page.items.push(shape(logo.clone()));
        page.items.push(shape(jpeg.clone()));
        page.items.push(shape(webp.clone()));
    }
    let pdf = to_pdf(&d, &fonts, "t", &Cancel::default()).unwrap();
    let body = String::from_utf8_lossy(&pdf.bytes);
    assert_eq!(body.matches("/Subtype/Image").count(), 3, "one image object per picture");
    assert!(body.contains("/DCTDecode"), "the JPEG is embedded as is");
    assert!(pdf.warnings.iter().all(|w| !w.contains("picture")), "{:?}", pdf.warnings);
}

#[test]
fn a_damaged_picture_is_left_out_with_a_warning() {
    let Some(fonts) = fonts() else { return };
    let rgba = reportcraft_layout::pixels::Rgba { width: 8, height: 8, pixels: vec![9; 256] };
    let png = reportcraft_layout::pixels::encode_png(&rgba).unwrap();
    // The header reads (so the layout keeps it), the pixel data is cut.
    let mut d = doc(1);
    d.pages[0].items.push(shape(picture(&png[..png.len() - 20])));
    let pdf = to_pdf(&d, &fonts, "t", &Cancel::default()).unwrap();
    assert!(pdf.warnings.iter().any(|w| w.contains("image/png picture") && w.contains("damaged")), "{:?}", pdf.warnings);
    assert!(!String::from_utf8_lossy(&pdf.bytes).contains("/Subtype/Image"));
}

#[test]
fn a_picture_much_larger_than_its_box_is_sampled_down_to_300_dpi() {
    let Some(fonts) = fonts() else { return };
    let rgba = reportcraft_layout::pixels::Rgba { width: 1200, height: 600, pixels: [90, 120, 150, 255].repeat(1200 * 600) };
    let big = picture(&reportcraft_layout::pixels::encode_png(&rgba).unwrap());
    let mut d = doc(1);
    // The shape's box is 40 × 10 mm: 473 × 119 pixels at 300 dpi.
    d.pages[0].items.push(shape(big));
    let pdf = to_pdf(&d, &fonts, "t", &Cancel::default()).unwrap();
    let body = String::from_utf8_lossy(&pdf.bytes);
    assert!(body.contains("/Width 473") && body.contains("/Height 119"), "sampled down");
    assert!(!body.contains("/Width 1200"));
}
