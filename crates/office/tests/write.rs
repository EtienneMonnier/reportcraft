//! The writers over a real layout: what the files hold, read back from their XML.

use std::io::Read;

use reportcraft_core::{Cancel, Column, FieldType, RowSet, Value};
use reportcraft_layout::{Datasets, Params, detail_table, layout, render_continuous};
use reportcraft_model::{Align, Band, Content, Element, Format, Report, TextStyle};
use reportcraft_office::{table_to_xlsx, to_docx, to_xlsx};

fn el(x: f64, w: f64, content: Content, format: Option<Format>, align: Align) -> Element {
    Element {
        x_mm: x,
        y_mm: 0.5,
        width_mm: w,
        height_mm: 5.0,
        style: TextStyle { align, ..TextStyle::default() },
        content,
        format,
        visible_if: None,
        background_formula: None,
        color_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    }
}

fn report() -> (Report, RowSet) {
    let mut r = Report::new("Rentals: Q4 / 2026");
    r.page.height_mm = 80.0;
    r.page_header = Band {
        height_mm: 6.0,
        elements: vec![
            el(0.0, 60.0, Content::Text { text: "Item".into() }, None, Align::Left),
            el(60.0, 30.0, Content::Text { text: "Since".into() }, None, Align::Left),
            el(90.0, 40.0, Content::Text { text: "Amount".into() }, None, Align::Right),
        ],
        page_break_before_if: None,
        visible_if: None,
        keep_with_next: false,
        can_shrink: false,
        page_break_after_if: None,
        rows_per_page: None,
        hide_on_first_page: false,
        hide_when_blank: false,
        fill_rows: false,
    };
    r.page_footer = Band {
        height_mm: 6.0,
        elements: vec![el(0.0, 30.0, Content::PageNumber, None, Align::Left)],
        page_break_before_if: None,
        visible_if: None,
        keep_with_next: false,
        can_shrink: false,
        page_break_after_if: None,
        rows_per_page: None,
        hide_on_first_page: false,
        hide_when_blank: false,
        fill_rows: false,
    };
    let money = Format::Currency { symbol: "€".into(), decimals: 2, symbol_after: true };
    r.detail = Band {
        height_mm: 6.0,
        elements: vec![
            el(0.0, 60.0, Content::Field { field: "item".into() }, None, Align::Left),
            el(
                60.0,
                30.0,
                Content::Field { field: "since".into() },
                Some(Format::Date { pattern: Some("%d/%m/%Y".into()), from: None }),
                Align::Left,
            ),
            Element {
                color_formula: Some("IF([amount] < 1240, \"#c00\", \"\")".into()),
                ..el(90.0, 40.0, Content::Field { field: "amount".into() }, Some(money), Align::Right)
            },
            el(140.0, 20.0, Content::Line { thickness_mm: 0.2, color: "#000".into() }, None, Align::Left),
        ],
        page_break_before_if: None,
        visible_if: None,
        keep_with_next: false,
        can_shrink: false,
        page_break_after_if: None,
        rows_per_page: None,
        hide_on_first_page: false,
        hide_when_blank: false,
        fill_rows: false,
    };
    let col = |n: &str, t| Column { name: n.into(), field_type: t };
    let rows = RowSet {
        columns: vec![col("item", FieldType::Text), col("since", FieldType::Text), col("amount", FieldType::Number)],
        rows: (0..12)
            .map(|i| {
                vec![
                    Value::Text(format!("Scaffold & tower <{i}>")),
                    Value::Text(format!("2026-10-{:02}", i + 1)),
                    Value::Number(1234.5 + f64::from(i)),
                ]
            })
            .collect(),
    };
    (r, rows)
}

fn part(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut out).unwrap();
    out
}

#[test]
fn xlsx_keeps_numbers_and_dates_typed() {
    let (r, rows) = report();
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    assert_eq!(out.warnings, ["12 line(s), box(es), barcode(s) or picture(s) are not written to XLSX (not supported yet, or a damaged picture)"]);
    let sheet = part(&out.bytes, "xl/worksheets/sheet1.xml");
    let styles = part(&out.bytes, "xl/styles.xml");
    let strings = part(&out.bytes, "xl/sharedStrings.xml");
    let workbook = part(&out.bytes, "xl/workbook.xml");
    assert!(workbook.contains("name=\"Rentals Q4  2026\""), "{workbook}");
    // Header once, then 12 rows; no page footer.
    assert_eq!(sheet.matches("<row ").count(), 13, "{sheet}");
    assert!(sheet.contains("<c r=\"C2\" s=\"") && sheet.contains("<v>1234.5</v>"), "amounts are numbers: {sheet}");
    // 2026-10-01 is Excel day 46296.
    assert!(sheet.contains("<v>46296</v>"), "dates are dates: {sheet}");
    assert!(styles.contains("formatCode=\"#,##0.00 &quot;€&quot;\""), "{styles}");
    assert!(styles.contains("formatCode=\"dd/mm/yyyy\""), "{styles}");
    assert!(styles.contains("rgb=\"FFCC0000\""), "red amounts: {styles}");
    assert!(strings.contains("Scaffold &amp; tower &lt;0&gt;") && !strings.contains("1 / 1"), "{strings}");
    assert_eq!(to_xlsx(&doc, &Cancel::default()).unwrap().bytes, out.bytes, "the same report gives the same file");
}

#[test]
fn xlsx_types_yes_no_and_writes_text_formats_as_the_report_shows_them() {
    let mut r = Report::new("Flags");
    r.locale = "fr".into();
    r.detail = Band {
        height_mm: 6.0,
        elements: vec![
            el(0.0, 30.0, Content::Field { field: "paid".into() }, Some(Format::Boolean { true_text: None, false_text: None }), Align::Left),
            el(
                40.0,
                30.0,
                Content::Field { field: "id".into() },
                Some(Format::Text { case: None, prefix: "Ref. ".into(), suffix: String::new() }),
                Align::Left,
            ),
        ],
        ..Band::default()
    };
    let col = |n: &str, t| Column { name: n.into(), field_type: t };
    let rows = RowSet {
        columns: vec![col("paid", FieldType::Bool), col("id", FieldType::Integer)],
        rows: vec![vec![Value::Bool(true), Value::Int(1042)], vec![Value::Bool(false), Value::Int(7)]],
    };
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    let sheet = part(&out.bytes, "xl/worksheets/sheet1.xml");
    let strings = part(&out.bytes, "xl/sharedStrings.xml");
    let styles = part(&out.bytes, "xl/styles.xml");
    // Yes/no: 1 and 0 under a format that shows the language's words, so the column filters and counts.
    assert!(styles.contains("&quot;Oui&quot;;&quot;Oui&quot;;&quot;Non&quot;"), "{styles}");
    assert!(sheet.contains("<v>1</v>") && sheet.contains("<v>0</v>") && !sheet.contains("t=\"b\""), "{sheet}");
    assert!(!strings.contains("Oui") && !strings.contains("Non"), "{strings}");
    // A text format: the words.
    assert!(["Ref. 1042", "Ref. 7"].iter().all(|s| strings.contains(s)), "{strings}");
    assert!(!sheet.contains("<v>1042</v>"), "{sheet}");
}

#[test]
fn data_only_files_keep_yes_no_typed() {
    let mut r = Report::new("Flags");
    let ticks = Format::Boolean { true_text: Some("✓ \"paid\"".into()), false_text: Some(String::new()) };
    r.detail =
        Band { height_mm: 6.0, elements: vec![el(0.0, 30.0, Content::Field { field: "paid".into() }, Some(ticks), Align::Left)], ..Band::default() };
    // 1 and 0 from a database without booleans read as yes and no; other text stays as it is.
    let rows = RowSet {
        columns: vec![Column { name: "paid".into(), field_type: FieldType::Integer }],
        rows: vec![vec![Value::Int(1)], vec![Value::Int(0)], vec![Value::Text("maybe".into())]],
    };
    let table = detail_table(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    assert_eq!(table.to_csv(',').split("\r\n").skip(1).collect::<Vec<_>>(), ["TRUE", "FALSE", "maybe", ""], "raw values in CSV");
    let out = table_to_xlsx(&table, &Cancel::default()).unwrap();
    let sheet = part(&out.bytes, "xl/worksheets/sheet1.xml");
    let styles = part(&out.bytes, "xl/styles.xml");
    // The words' quotes can't be written inside an Excel format literal: they are left out.
    assert!(styles.contains("&quot;✓ paid&quot;;&quot;✓ paid&quot;;&quot;&quot;"), "{styles}");
    assert!(sheet.contains("<v>1</v>") && sheet.contains("<v>0</v>"), "{sheet}");
}

#[test]
fn docx_keeps_the_pages_and_positions() {
    let (r, rows) = report();
    let doc = layout(&r, &rows, &Params::new()).unwrap();
    assert_eq!(doc.pages.len(), 2);
    let out = to_docx(&doc, &Cancel::default()).unwrap();
    let xml = part(&out.bytes, "word/document.xml");
    assert_eq!(xml.matches("<w:pageBreakBefore").count(), 1, "one break between two pages");
    assert!(xml.contains("Scaffold &amp; tower &lt;0&gt;") && xml.contains("1 / 2") && xml.contains("2 / 2"));
    // Amounts sit on a right tab at the right edge of their box (15 + 90 + 40 mm, less the margin).
    assert!(xml.contains("<w:tab w:val=\"right\" w:leader=\"none\" w:pos=\"7370\""), "{xml}");
    assert!(xml.contains("<w:spacing w:before=\"0\" w:after=\"0\" w:line=\""), "{xml}");
    assert!(xml.contains("w:lineRule=\"exact\""));
    assert!(xml.contains("<w:color w:val=\"cc0000\""), "red amounts: {xml}");
    let section = xml.rsplit("<w:sectPr").next().unwrap();
    assert!(section.contains("w:w=\"11906\"") && section.contains("w:h=\"4535\""), "page size: {section}");
    assert_eq!(out.warnings.len(), 1);
    assert_eq!(to_docx(&doc, &Cancel::default()).unwrap().bytes, out.bytes, "the same report gives the same file");
}

#[test]
fn a_cancelled_export_stops_and_empty_reports_still_write() {
    let (r, rows) = report();
    let doc = layout(&r, &rows, &Params::new()).unwrap();
    let cancel = Cancel::default();
    cancel.cancel();
    assert!(to_docx(&doc, &cancel).is_err());
    assert!(to_xlsx(&doc, &cancel).is_err());
    let empty = layout(&Report::new(""), &RowSet::default(), &Params::new()).unwrap();
    assert!(!to_docx(&empty, &Cancel::default()).unwrap().bytes.is_empty());
    let sheet = to_xlsx(&empty, &Cancel::default()).unwrap();
    assert!(part(&sheet.bytes, "xl/workbook.xml").contains("name=\"Report\""));
}

#[test]
fn docx_draws_backgrounds_lines_boxes_and_barcodes_behind_the_text() {
    use reportcraft_model::{Color, EcLevel, Symbology};
    let shape = |x: f64, w: f64, h: f64, content: Content| Element {
        x_mm: x,
        y_mm: 2.0,
        width_mm: w,
        height_mm: h,
        style: TextStyle::default(),
        content,
        format: None,
        visible_if: None,
        color_formula: None,
        background_formula: None,
        can_grow: false,
        flow: None,
        bold_if: None,
    };
    let mut r = Report::new("Shapes");
    r.report_header = Band {
        height_mm: 40.0,
        elements: vec![
            shape(0.0, 100.0, 0.0, Content::Line { thickness_mm: 0.5, color: "#335599".into() }),
            shape(0.0, 40.0, 20.0, Content::Rect { border_mm: 0.4, border_color: "#c00".into(), fill: Some("#ffeecc".into()) }),
            shape(
                50.0,
                30.0,
                30.0,
                Content::Barcode {
                    symbology: Symbology::Qr,
                    field: None,
                    text: Some("x".into()),
                    show_text: false,
                    ec_level: EcLevel::M,
                    check: false,
                },
            ),
            shape(90.0, 20.0, 10.0, Content::Line { thickness_mm: 0.3, color: "#000".into() }),
            Element {
                style: TextStyle { background: Some(Color(0, 0, 0xff)), ..TextStyle::default() },
                ..shape(120.0, 30.0, 6.0, Content::Text { text: "on blue".into() })
            },
        ],
        page_break_before_if: None,
        visible_if: None,
        keep_with_next: false,
        can_shrink: false,
        page_break_after_if: None,
        rows_per_page: None,
        hide_on_first_page: false,
        hide_when_blank: false,
        fill_rows: false,
    };
    let doc = layout(&r, &RowSet::default(), &Params::new()).unwrap();
    let out = to_docx(&doc, &Cancel::default()).unwrap();
    // The diagonal line is the only shape left out.
    assert_eq!(out.warnings, ["1 line(s), box(es), barcode(s) or picture(s) are not written to DOCX (not supported yet, or a damaged picture)"]);
    let xml = part(&out.bytes, "word/document.xml");
    // A line, a fill and four border edges, a barcode, a background: 8 pictures.
    assert_eq!(xml.matches("<wp:anchor ").count(), 8, "{xml}");
    assert_eq!(xml.matches(r#"behindDoc="1""#).count(), 8);
    assert_eq!(xml.matches("<wp:wrapNone />").count(), 8);
    assert!(!xml.contains("wrapSquare"));
    let mut ids: Vec<&str> = xml.match_indices(r#"<wp:docPr id=""#).map(|(i, _)| xml.get(i + 14..i + 16).unwrap_or("")).collect();
    let n = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), n, "every drawing has its own id");
    assert!(xml.contains("on blue"));
    assert_eq!(to_docx(&doc, &Cancel::default()).unwrap().bytes, out.bytes, "still the same bytes for the same report");
}

#[test]
fn docx_writes_a_dashboard_page_with_frames_and_keeps_reports_flowing() {
    use reportcraft_layout::{Document, Item, Page};
    let text = |x: f64, y: f64, size_pt: f64, t: &str| Item {
        x_mm: x,
        y_mm: y,
        width_mm: 40.0,
        height_mm: size_pt * 0.45,
        style: TextStyle { size_pt, ..TextStyle::default() },
        text: t.into(),
        shape: None,
        cell: None,
        pick: None,
        chart: None,
        angle: None,
    };
    // A 40 pt total at 20 mm (ending near 37 mm) beside a slicer's lines at 22, 27 and 32 mm: a
    // flow would push the lines below the total.
    let dashboard = Page { items: vec![text(60.0, 20.0, 40.0, "2 480,50"), text(10.0, 22.0, 10.0, "Annecy"), text(10.0, 27.0, 10.0, "Lyon")] };
    // A title set a little tight over its subtitle (pushed less than 2 mm) stays a flow.
    let report = Page { items: vec![text(10.0, 10.0, 18.0, "Rentals"), text(10.0, 16.0, 10.0, "October")] };
    let doc = |pages| Document {
        title: "t".into(),
        width_mm: 210.0,
        height_mm: 297.0,
        margin_mm: 10.0,
        pages,
        warnings: Vec::new(),
        locale: String::new(),
    };
    let xml = part(&to_docx(&doc(vec![report.clone(), dashboard]), &Cancel::default()).unwrap().bytes, "word/document.xml");
    // The dashboard's three texts are frames placed from the page's corner; the report's are not.
    assert_eq!(xml.matches("<w:framePr").count(), 3, "{xml}");
    let lyon = xml.split("<w:p ").find(|p| p.contains(">Lyon<")).unwrap();
    assert!(lyon.contains("w:hAnchor=\"page\"") && lyon.contains("w:vAnchor=\"page\""), "{lyon}");
    assert!(lyon.contains("w:x=\"567\"") && lyon.contains("w:y=\"1531\""), "10 mm and 27 mm in twips: {lyon}");
    let october = xml.split("<w:p ").find(|p| p.contains(">October<")).unwrap();
    assert!(!october.contains("framePr"), "{october}");
    // The second page still starts on a page of its own, with its break on the empty anchor.
    assert_eq!(xml.matches("<w:pageBreakBefore").count(), 1);
    let single = part(&to_docx(&doc(vec![report]), &Cancel::default()).unwrap().bytes, "word/document.xml");
    assert!(!single.contains("framePr"));
}

#[test]
fn docx_writes_a_turned_text_as_a_text_box_turned_about_its_corner() {
    use reportcraft_layout::{Document, Item, Page};
    let text = |x: f64, y: f64, t: &str, angle| Item {
        x_mm: x,
        y_mm: y,
        width_mm: 20.0,
        height_mm: 3.0,
        style: TextStyle { size_pt: 7.0, align: Align::Right, ..TextStyle::default() },
        text: t.into(),
        shape: None,
        cell: None,
        pick: None,
        chart: None,
        angle,
    };
    // A chart's name turned 45° about its top right corner, (50, 50) mm, under a level text.
    let page = Page { items: vec![text(10.0, 10.0, "Total", None), text(30.0, 50.0, "Pressure washer & <crane>", Some(45.0))] };
    let doc = Document {
        title: "t".into(),
        width_mm: 210.0,
        height_mm: 297.0,
        margin_mm: 10.0,
        pages: vec![page],
        warnings: Vec::new(),
        locale: String::new(),
    };
    let xml = part(&to_docx(&doc, &Cancel::default()).unwrap().bytes, "word/document.xml");
    // One text box, its text escaped, turned 315° clockwise (45° counter-clockwise), and nothing
    // left of the run that held its place; the level text is still a paragraph.
    assert_eq!(xml.matches("<wps:wsp>").count(), 1, "{xml}");
    assert!(xml.contains(">Pressure washer &amp; &lt;crane&gt;</w:t>"), "{xml}");
    assert_eq!(xml.matches("Pressure washer").count(), 1, "not also a paragraph: {xml}");
    assert!(xml.contains(r#"<a:xfrm rot="18900000">"#), "{xml}");
    assert!(!xml.contains("@@reportcraft"), "{xml}");
    assert!(xml.contains(">Total</w:t>"), "{xml}");
    // DrawingML turns the box about its centre: its top right corner lands on the pivot.
    let numbers =
        |from: &str, to: char| -> Vec<f64> { xml.split(from).skip(1).filter_map(|s| s.split(to).next().and_then(|n| n.parse().ok())).collect() };
    let mm = |emu: f64| emu / 36_000.0;
    let (offsets, cx, cy) = (numbers("<wp:posOffset>", '<'), numbers("<wp:extent cx=\"", '"'), numbers("\" cy=\"", '"'));
    let (x, y, w, h) = (mm(offsets[0]), mm(offsets[1]), mm(cx[0]), mm(cy[0]));
    let (s, c) = 315f64.to_radians().sin_cos();
    let (dx, dy) = (w / 2.0, -h / 2.0);
    let corner = (x + w / 2.0 + dx * c - dy * s, y + h / 2.0 + dx * s + dy * c);
    assert!((corner.0 - 50.0).abs() < 0.01 && (corner.1 - 50.0).abs() < 0.01, "{corner:?}");
}

#[test]
fn docx_draws_chart_wedges_as_pictures() {
    let (mut r, rows) = report();
    r.detail.elements.retain(|e| !matches!(e.content, Content::Line { .. }));
    r.report_footer = Band {
        height_mm: 50.0,
        elements: vec![Element {
            content: Content::Chart {
                chart: reportcraft_model::ChartKind::Pie,
                category: "since".into(),
                value: "amount".into(),
                function: reportcraft_model::AggregateFn::Sum,
                title: None,
                axis: false,
                hide_values: false,
                series: None,
                stacked: false,
                percent: false,
                more_values: Vec::new(),
                legend: None,
                line: None,
                x: None,
            },
            ..el(0.0, 120.0, Content::Text { text: String::new() }, None, Align::Left)
        }],
        page_break_before_if: None,
        visible_if: None,
        keep_with_next: false,
        can_shrink: false,
        page_break_after_if: None,
        rows_per_page: None,
        hide_on_first_page: false,
        hide_when_blank: false,
        fill_rows: false,
    };
    if let Some(e) = r.report_footer.elements.first_mut() {
        e.height_mm = 45.0;
    }
    r.page.height_mm = 297.0;
    let doc = layout(&r, &rows, &Params::new()).unwrap();
    let out = to_docx(&doc, &Cancel::default()).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let xml = part(&out.bytes, "word/document.xml");
    // 12 wedges and their 12 legend squares that fit (as many as rows of the legend fit).
    assert!(xml.matches("<wp:anchor ").count() >= 12, "{}", xml.matches("<wp:anchor ").count());
}

#[test]
fn docx_draws_pictures_with_jpeg_converted_to_png() {
    use reportcraft_core::image::{ImageData, Picture};
    use reportcraft_layout::pixels::{Rgba, decode, encode_png};
    use reportcraft_model::ImageFit;
    let png = encode_png(&Rgba { width: 3, height: 1, pixels: [0, 128, 255, 255].repeat(3) }).unwrap();
    let jpeg = include_bytes!("../../layout/tests/pictures/red-blue-4x2.jpg");
    let webp = include_bytes!("../../layout/tests/pictures/red-blue-4x2.webp");
    let image = |x: f64, bytes: &[u8]| Element {
        x_mm: x,
        y_mm: 0.0,
        width_mm: 30.0,
        height_mm: 30.0,
        content: Content::Image { data: Some(ImageData(bytes.into())), field: None, fit: ImageFit::Contain, anchor: None },
        ..el(0.0, 1.0, Content::Text { text: String::new() }, None, Align::Left)
    };
    let mut r = Report::new("Pictures");
    r.report_header = Band { height_mm: 40.0, elements: vec![image(0.0, &png), image(40.0, jpeg), image(80.0, webp)], ..Band::default() };
    let doc = layout(&r, &RowSet::default(), &Params::new()).unwrap();
    let out = to_docx(&doc, &Cancel::default()).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let xml = part(&out.bytes, "word/document.xml");
    assert_eq!(xml.matches("<wp:anchor ").count(), 3, "{xml}");
    // 3 × 1 pixels kept in proportion in a 30 mm square: 30 × 10 mm, as EMUs.
    assert!(xml.contains(r#"<wp:extent cx="1080000" cy="360000" />"#), "{xml}");
    // Every media file is PNG; the JPEG's and the WebP's colours survive the conversion.
    let media = media_parts(&out.bytes);
    assert_eq!(media.len(), 3);
    assert!(media.contains(&png));
    for converted in media.iter().filter(|m| **m != png) {
        let picture = Picture::read(converted).unwrap();
        assert_eq!(picture.format, reportcraft_core::image::ImageFormat::Png);
        let pixels = decode(&picture).unwrap();
        assert_eq!((pixels.width, pixels.height), (4, 2));
        assert!(pixels.pixels[0] > 200 && pixels.pixels[2] < 60, "red on the left");
    }
}

/// The files under `word/media/`.
fn media_parts(docx: &[u8]) -> Vec<Vec<u8>> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).unwrap();
    let names: Vec<String> =
        zip.file_names().filter_map(Result::ok).filter(|n| n.starts_with("word/media/") && !n.ends_with('/')).map(|n| n.into_owned()).collect();
    names
        .iter()
        .map(|n| {
            let mut bytes = Vec::new();
            zip.by_name(n).unwrap().read_to_end(&mut bytes).unwrap();
            bytes
        })
        .collect()
}

#[test]
fn xlsx_places_pictures_and_barcodes_on_their_rows() {
    use reportcraft_core::image::ImageData;
    use reportcraft_layout::pixels::{Rgba, encode_png};
    use reportcraft_model::{EcLevel, ImageFit, Symbology};
    let png = |w: u32, h: u32| encode_png(&Rgba { width: w, height: h, pixels: [30, 60, 90, 255].repeat((w * h) as usize) }).unwrap();
    let at = |x: f64, y: f64, w: f64, h: f64, content: Content| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        ..el(0.0, 1.0, content, None, Align::Left)
    };
    let mut r = Report::new("Catalogue");
    r.report_header = Band {
        height_mm: 22.0,
        elements: vec![
            at(0.0, 0.0, 40.0, 20.0, Content::Image { data: Some(ImageData(png(80, 40).into())), field: None, fit: ImageFit::Contain, anchor: None }),
            at(50.0, 2.0, 100.0, 6.0, Content::Text { text: "Catalogue".into() }),
        ],
        ..Band::default()
    };
    r.detail = Band {
        height_mm: 26.0,
        elements: vec![
            at(0.0, 1.0, 30.0, 24.0, Content::Image { data: None, field: Some("photo".into()), fit: ImageFit::Stretch, anchor: None }),
            at(50.0, 9.0, 60.0, 5.0, Content::Field { field: "item".into() }),
            at(
                120.0,
                1.0,
                24.0,
                24.0,
                Content::Barcode {
                    symbology: Symbology::Qr,
                    field: Some("item".into()),
                    text: None,
                    show_text: false,
                    ec_level: EcLevel::M,
                    check: false,
                },
            ),
        ],
        ..Band::default()
    };
    let photo = reportcraft_core::image::Picture::read(&png(30, 24)).unwrap().data_uri();
    let rows = RowSet {
        columns: vec![Column { name: "item".into(), field_type: FieldType::Text }, Column { name: "photo".into(), field_type: FieldType::Text }],
        rows: vec![vec![Value::Text("Lift".into()), Value::Text(photo)], vec![Value::Text("Saw".into()), Value::Null]],
    };
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let drawing = part(&out.bytes, "xl/drawings/drawing1.xml");
    // The logo, one photo, two QR codes: each anchored at its row (0: the title's, 1 and 2: the items').
    let anchors: Vec<(String, String)> = drawing
        .split("<xdr:from>")
        .skip(1)
        .map(|a| {
            let tag = |t: &str| a.split(&format!("<xdr:{t}>")).nth(1).and_then(|x| x.split('<').next()).unwrap_or("").to_owned();
            (tag("col"), tag("row"))
        })
        .collect();
    let mut rows_of: Vec<&str> = anchors.iter().map(|(_, r)| r.as_str()).collect();
    rows_of.sort_unstable();
    assert_eq!(rows_of, ["0", "1", "1", "2"], "{anchors:?}");
    // Pictures get columns of their own, left of the text: the logo and the photo in column A.
    assert!(anchors.iter().filter(|(c, _)| c == "0").count() == 2, "{anchors:?}");
    let sheet = part(&out.bytes, "xl/worksheets/sheet1.xml");
    // Rows grow to their pictures, in whole pixels: 20 mm (57 pt) for the logo's, 24 mm (68.25 pt)
    // for an item's photo and QR code; text beside them is centred.
    assert!(sheet.contains(r#"<row r="1" spans="2:2" ht="57""#), "{sheet}");
    assert_eq!(sheet.matches(r#"ht="68.25""#).count(), 2, "{sheet}");
    assert!(part(&out.bytes, "xl/styles.xml").contains(r#"vertical="center""#));
    assert!(sheet.contains("Lift") || part(&out.bytes, "xl/sharedStrings.xml").contains("Lift"));
}

/// A report of sales by branch: a line per row, then stacked bars of the amount by branch and
/// kind (titled, one decimal) and a pie of it; and its rows (Nice's sale below zero).
fn sales_charts() -> (Report, RowSet) {
    use reportcraft_model::{AggregateFn, ChartKind};
    let at = |x: f64, y: f64, w: f64, h: f64, content: Content| Element {
        x_mm: x,
        y_mm: y,
        width_mm: w,
        height_mm: h,
        ..el(0.0, 1.0, content, None, Align::Left)
    };
    let chart = |kind, title: Option<&str>, series: Option<&str>| Content::Chart {
        chart: kind,
        category: "branch".into(),
        value: "amount".into(),
        function: AggregateFn::Sum,
        title: title.map(str::to_owned),
        axis: true,
        hide_values: false,
        series: series.map(str::to_owned),
        stacked: true,
        percent: false,
        more_values: Vec::new(),
        legend: None,
        line: None,
        x: None,
    };
    let mut r = Report::new("Sales");
    r.detail = Band { height_mm: 6.0, elements: vec![at(0.0, 0.5, 40.0, 5.0, Content::Field { field: "branch".into() })], ..Band::default() };
    r.report_footer = Band {
        height_mm: 60.0,
        elements: vec![
            at(0.0, 0.5, 40.0, 5.0, Content::Text { text: "Totals".into() }),
            Element {
                format: Some(Format::Number { decimals: 1, grouping: true }),
                ..at(0.0, 8.0, 90.0, 50.0, chart(ChartKind::Bar, Some("By branch"), Some("kind")))
            },
            at(100.0, 8.0, 80.0, 50.0, chart(ChartKind::Pie, None, None)),
        ],
        ..Band::default()
    };
    let col = |n: &str, t| Column { name: n.into(), field_type: t };
    let row = |b: &str, k: &str, a: f64| vec![Value::Text(b.into()), Value::Text(k.into()), Value::Number(a)];
    let rows = RowSet {
        columns: vec![col("branch", FieldType::Text), col("kind", FieldType::Text), col("amount", FieldType::Number)],
        rows: vec![
            row("Lyon", "Sale", 10.0),
            row("Lyon", "Rent", 4.0),
            row("Paris", "Rent", 6.0),
            row("Lyon", "Sale", 2.0),
            row("Nice", "Sale", -3.0),
        ],
    };
    (r, rows)
}

#[test]
fn xlsx_makes_native_charts_from_their_totals_on_a_sheet_of_their_own() {
    let (mut r, rows) = sales_charts();
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    assert!(out.warnings.is_empty(), "a chart's bars and labels aren't left out, they are the chart: {:?}", out.warnings);
    let workbook = part(&out.bytes, "xl/workbook.xml");
    assert!(workbook.contains(r#"<sheet name="Sales""#) && workbook.contains(r#"<sheet name="Chart data""#), "{workbook}");
    // The report's sheet: five rows, "Totals", then the charts' row; none of the charts' labels.
    let sheet = part(&out.bytes, "xl/worksheets/sheet1.xml");
    assert_eq!(sheet.matches("<row ").count(), 7, "{sheet}");
    assert_eq!(sheet.matches("<c ").count(), 6, "{sheet}");
    // Both charts anchored on the charts' row (the seventh), each in the column of its left edge.
    let drawing = part(&out.bytes, "xl/drawings/drawing1.xml");
    let anchors: Vec<(String, String)> = drawing
        .split("<xdr:from>")
        .skip(1)
        .map(|a| {
            let tag = |t: &str| a.split(&format!("<xdr:{t}>")).nth(1).and_then(|x| x.split('<').next()).unwrap_or("").to_owned();
            (tag("col"), tag("row"))
        })
        .collect();
    assert_eq!(anchors, [("0".to_owned(), "6".to_owned()), ("1".to_owned(), "6".to_owned())], "{drawing}");
    // The totals: the bars' title, headings and a line per category (a blank where no row has
    // both), then the pie's, without a title and with the totals above zero only.
    let totals = part(&out.bytes, "xl/worksheets/sheet2.xml");
    let strings = part(&out.bytes, "xl/sharedStrings.xml");
    for s in ["By branch", "branch", "Sale", "Rent", "Lyon", "Paris", "Nice", "amount"] {
        assert!(strings.contains(&format!(">{s}<")), "{s}: {strings}");
    }
    // A cell's number and whether it has a style (the bars' totals have the chart's format).
    let number = |cell: &str| {
        let c = totals.split(&format!(r#"<c r="{cell}""#)).nth(1)?.split("</c>").next()?;
        Some((c.split("<v>").nth(1)?.split('<').next()?.to_owned(), c.starts_with(" s=")))
    };
    for (cell, v, styled) in [("B3", "12", true), ("C3", "4", true), ("C4", "6", true), ("B5", "-3", true), ("B8", "16", false), ("B9", "6", false)] {
        assert_eq!(number(cell), Some((v.to_owned(), styled)), "{cell}: {totals}");
    }
    assert!(!totals.contains(r#"r="B4""#) && !totals.contains(r#"r="A10""#), "no sale in Paris, no wedge for Nice: {totals}");
    assert!(part(&out.bytes, "xl/styles.xml").contains(r##"formatCode="#,##0.0""##));
    // The bars: stacked, a series per kind in its colour, read from the totals, scaled and labelled
    // in the chart's format, under a legend at the top.
    let bars = part(&out.bytes, "xl/charts/chart1.xml");
    assert!(bars.contains(r#"<c:grouping val="stacked"/>"#) && bars.matches("<c:barChart>").count() == 1, "{bars}");
    assert!(bars.contains("<c:f>'Chart data'!$A$3:$A$5</c:f>") && bars.contains("<c:f>'Chart data'!$C$3:$C$5</c:f>"), "{bars}");
    assert!(bars.contains("<c:f>'Chart data'!$B$2</c:f>"), "series named by their heading: {bars}");
    assert!(bars.contains(r#"<a:srgbClr val="3B6EA8"/>"#) && bars.contains(r#"<a:srgbClr val="E08A2E"/>"#), "{bars}");
    assert!(bars.contains("By branch") && bars.contains(r#"<c:legendPos val="t"/>"#), "{bars}");
    assert!(bars.contains(r##"<c:numFmt formatCode="#,##0.0" sourceLinked="0"/>"##) && bars.contains("<c:majorGridlines>"), "{bars}");
    // The pie: a wedge per total above zero, each in its colour, shares on them, no title.
    let pie = part(&out.bytes, "xl/charts/chart2.xml");
    assert!(pie.contains("<c:pieChart>") && pie.contains("<c:f>'Chart data'!$B$8:$B$9</c:f>"), "{pie}");
    assert_eq!(pie.matches("<c:dPt>").count(), 2, "{pie}");
    assert!(pie.contains("<c:showPercent val=\"1\"/>") && pie.contains(r#"<c:autoTitleDeleted val="1"/>"#), "{pie}");
    assert_eq!(to_xlsx(&doc, &Cancel::default()).unwrap().bytes, out.bytes, "the same report gives the same file");

    // In French, the sheet of totals has a French name; with no rows, no chart and no such sheet.
    r.locale = "fr".into();
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    assert!(part(&to_xlsx(&doc, &Cancel::default()).unwrap().bytes, "xl/workbook.xml").contains(r#"<sheet name="Données des graphiques""#));
    let empty = RowSet { columns: rows.columns.clone(), rows: Vec::new() };
    let doc = render_continuous(&r, &empty, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    assert_eq!(part(&out.bytes, "xl/workbook.xml").matches("<sheet ").count(), 1);
    assert!(zip::ZipArchive::new(std::io::Cursor::new(&out.bytes)).unwrap().by_name("xl/charts/chart1.xml").is_err());
}

#[test]
fn xlsx_stacks_bars_to_100_percent_from_the_totals() {
    use reportcraft_model::{AggregateFn, ChartKind};
    let mut r = Report::new("Shares");
    r.report_footer = Band {
        height_mm: 60.0,
        elements: vec![Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 90.0,
            height_mm: 50.0,
            format: Some(Format::Currency { symbol: "€".into(), decimals: 0, symbol_after: true }),
            ..el(
                0.0,
                1.0,
                Content::Chart {
                    chart: ChartKind::Bar,
                    category: "branch".into(),
                    value: "amount".into(),
                    function: AggregateFn::Sum,
                    title: None,
                    axis: true,
                    hide_values: false,
                    series: Some("kind".into()),
                    stacked: true,
                    percent: true,
                    more_values: Vec::new(),
                    legend: None,
                    line: None,
                    x: None,
                },
                None,
                Align::Left,
            )
        }],
        ..Band::default()
    };
    let col = |n: &str, t| Column { name: n.into(), field_type: t };
    let row = |b: &str, k: &str, a: f64| vec![Value::Text(b.into()), Value::Text(k.into()), Value::Number(a)];
    let rows = RowSet {
        columns: vec![col("branch", FieldType::Text), col("kind", FieldType::Text), col("amount", FieldType::Number)],
        rows: vec![row("Lyon", "Sale", 12.0), row("Lyon", "Rent", 4.0), row("Paris", "Rent", 6.0)],
    };
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    // Excel's own 100 % stacked columns over the totals (not the shares), its scale in percent.
    let chart = part(&out.bytes, "xl/charts/chart1.xml");
    assert!(chart.contains(r#"<c:grouping val="percentStacked"/>"#), "{chart}");
    assert!(chart.contains(r#"<c:numFmt formatCode="0%" sourceLinked="0"/>"#), "{chart}");
    let totals = part(&out.bytes, "xl/worksheets/sheet2.xml");
    assert!(totals.contains("<v>12</v>") && totals.contains("<v>4</v>") && !totals.contains("<v>0.75</v>"), "{totals}");
}

#[test]
fn xlsx_charts_several_value_fields_as_series_named_by_their_fields() {
    use reportcraft_model::{AggregateFn, ChartKind};
    let mut r = Report::new("Values");
    r.report_footer = Band {
        height_mm: 60.0,
        elements: vec![Element {
            x_mm: 0.0,
            y_mm: 0.0,
            width_mm: 90.0,
            height_mm: 50.0,
            format: Some(Format::Currency { symbol: "€".into(), decimals: 0, symbol_after: true }),
            ..el(
                0.0,
                1.0,
                Content::Chart {
                    chart: ChartKind::Bar,
                    category: "branch".into(),
                    value: "amount".into(),
                    more_values: vec!["cost".into()],
                    function: AggregateFn::Sum,
                    title: None,
                    axis: true,
                    hide_values: false,
                    series: Some("kind".into()),
                    stacked: false,
                    percent: false,
                    legend: None,
                    line: None,
                    x: None,
                },
                None,
                Align::Left,
            )
        }],
        ..Band::default()
    };
    let col = |n: &str, t| Column { name: n.into(), field_type: t };
    let row = |b: &str, k: &str, a: f64| vec![Value::Text(b.into()), Value::Text(k.into()), Value::Number(a), Value::Number(a / 2.0)];
    let rows = RowSet {
        columns: vec![col("branch", FieldType::Text), col("kind", FieldType::Text), col("amount", FieldType::Number), col("cost", FieldType::Number)],
        rows: vec![row("Lyon", "Sale", 12.0), row("Lyon", "Rent", 4.0), row("Paris", "Rent", 6.0)],
    };
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    // Two series, the amount and the cost, named by their fields, with a legend; clustered.
    let chart = part(&out.bytes, "xl/charts/chart1.xml");
    assert!(chart.contains(r#"<c:grouping val="clustered"/>"#) && chart.matches("<c:ser>").count() == 2, "{chart}");
    assert!(chart.contains("<c:legend>"), "{chart}");
    let strings = part(&out.bytes, "xl/sharedStrings.xml");
    assert!(strings.contains(">amount<") && strings.contains(">cost<"), "{strings}");
    let totals = part(&out.bytes, "xl/worksheets/sheet2.xml");
    assert!(totals.contains("<v>16</v>") && totals.contains("<v>8</v>") && totals.contains("<v>3</v>"), "{totals}");
}

#[test]
fn xlsx_writes_each_stacks_total_over_it_and_faded_parts_labels_dark() {
    let (r, rows) = sales_charts();
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    let bars = part(&out.bytes, "xl/charts/chart1.xml");
    let strings = part(&out.bytes, "xl/sharedStrings.xml");
    let totals = part(&out.bytes, "xl/worksheets/sheet2.xml");
    let number = |cell: &str| {
        let c = totals.split(&format!(r#"<c r="{cell}""#)).nth(1)?.split("</c>").next()?;
        Some((c.split("<v>").nth(1)?.split('<').next()?.to_owned(), c.starts_with(" s=")))
    };
    // Two series of bars, and the stacks' totals carried by a line (third series) with neither
    // stroke nor markers, written above each stack (under Nice's, all below zero), out of the
    // legend; the totals in a "Total" column of their own (16, 6, -3).
    assert!(bars.contains(r#"<c:grouping val="stacked"/>"#) && bars.matches("<c:ser>").count() == 3, "{bars}");
    let line = bars.split("<c:lineChart>").nth(1).and_then(|l| l.split("</c:lineChart>").next()).unwrap_or_default();
    assert!(line.contains("<c:f>'Chart data'!$D$3:$D$5</c:f>") && line.contains(r#"<c:symbol val="none"/>"#), "{line}");
    assert!(line.contains(r#"<c:spPr><a:ln><a:noFill/></a:ln></c:spPr>"#) && line.contains(r#"<c:dLblPos val="t"/>"#), "{line}");
    assert!(line.contains(r#"<c:dLbl><c:idx val="2"/>"#) && line.contains(r#"<c:dLblPos val="b"/>"#), "Nice's under it: {line}");
    assert!(bars.contains(r#"<c:legendEntry><c:idx val="2"/><c:delete val="1"/></c:legendEntry>"#), "{bars}");
    assert!(strings.contains(">Total<"), "{strings}");
    for (cell, v) in [("D3", "16"), ("D4", "6"), ("D5", "-3")] {
        assert_eq!(number(cell), Some((v.to_owned(), true)), "{cell}: {totals}");
    }

    // Highlighted (a filter on Lyon): the parts left out faded, their labels dark, the others'
    // white, each point its own colour.
    let lyon = [reportcraft_layout::Filter { field: "branch".into(), values: vec!["Lyon".into()], range: None }];
    let doc = reportcraft_layout::render_continuous_view(
        &r,
        &rows,
        &Datasets::new(),
        &Params::new(),
        &Cancel::default(),
        &reportcraft_layout::NoPictureFiles,
        &lyon,
    )
    .unwrap();
    let faded = part(&to_xlsx(&doc, &Cancel::default()).unwrap().bytes, "xl/charts/chart1.xml");
    let sale = faded.split("<c:ser>").nth(1).unwrap_or_default();
    assert!(sale.contains(r#"<c:dLbl><c:idx val="2"/>"#) && !sale.contains(r#"<c:dLbl><c:idx val="0"/>"#), "Nice's sale faded, Lyon's not: {sale}");
    assert!(sale.contains(r#"<a:srgbClr val="333333"/>"#) && sale.contains(r#"<a:srgbClr val="FFFFFF"/>"#), "{sale}");
}

#[test]
fn xlsx_places_a_chart_legend_where_the_report_does() {
    use reportcraft_model::{ChartKind, LegendPosition};
    let (mut r, rows) = sales_charts();
    let set = |r: &mut Report, at: usize, legend: Option<LegendPosition>| {
        if let Some(Content::Chart { legend: l, .. }) = r.report_footer.elements.get_mut(at).map(|e| &mut e.content) {
            *l = legend;
        }
    };
    let charts = |r: &Report| {
        let doc = render_continuous(r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
        let out = to_xlsx(&doc, &Cancel::default()).unwrap();
        (part(&out.bytes, "xl/charts/chart1.xml"), part(&out.bytes, "xl/charts/chart2.xml"))
    };
    // By default, the series' legend on top and the pie's on the right.
    let (bars, pie) = charts(&r);
    assert!(bars.contains(r#"<c:legendPos val="t"/>"#) && pie.contains(r#"<c:legendPos val="r"/>"#));
    for (legend, pos) in [(LegendPosition::Bottom, "b"), (LegendPosition::Left, "l"), (LegendPosition::Right, "r"), (LegendPosition::Top, "t")] {
        set(&mut r, 1, Some(legend));
        set(&mut r, 2, Some(legend));
        let (bars, pie) = charts(&r);
        let at = format!(r#"<c:legendPos val="{pos}"/>"#);
        assert!(bars.contains(&at) && pie.contains(&at), "{legend:?}");
    }
    set(&mut r, 1, Some(LegendPosition::Hidden));
    set(&mut r, 2, Some(LegendPosition::Hidden));
    let (bars, pie) = charts(&r);
    assert!(!bars.contains("<c:legend>") && !pie.contains("<c:legend>"), "{pie}");
    assert!(r.report_footer.elements.iter().any(|e| matches!(e.content, Content::Chart { chart: ChartKind::Pie, .. })));
}

#[test]
fn xlsx_draws_a_scatter_natively_each_point_named_by_its_category() {
    use reportcraft_model::{AggregateFn, ChartKind, ChartValue};
    let (mut r, rows) = sales_charts();
    // The amount (up) by the rows counted (across) of each branch, split by kind.
    if let Some(Content::Chart { chart, x, .. }) = r.report_footer.elements.get_mut(1).map(|e| &mut e.content) {
        *chart = ChartKind::Scatter;
        let format = Some(Format::Number { decimals: 0, grouping: true });
        *x = Some(Box::new(ChartValue { value: "amount".into(), function: Some(AggregateFn::Count), format }));
    }
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    // Each kind's totals across, then up: Lyon's two sales (12), its rent (4); Paris's rent (6);
    // Nice's sale (-3).
    let sheet = part(&out.bytes, "xl/worksheets/sheet2.xml");
    let value = |cell: &str| {
        sheet
            .split(&format!(r#"<c r="{cell}""#))
            .nth(1)
            .filter(|rest| !rest.starts_with("/>") && !rest.starts_with(r#" s="1"/>"#))
            .and_then(|rest| rest.split("</c>").next())
            .and_then(|c| c.split("<v>").nth(1))
            .and_then(|v| v.split("</v>").next())
            .map(str::to_owned)
    };
    let row = |n: u32| ["B", "C", "D", "E"].map(|c| value(&format!("{c}{n}")));
    let some = |v: &str| Some(v.to_owned());
    assert_eq!(row(3), [some("2"), some("12"), some("1"), some("4")], "{sheet}");
    assert_eq!(row(4), [None, None, some("1"), some("6")], "{sheet}");
    assert_eq!(row(5), [some("1"), some("-3"), None, None], "{sheet}");
    // A scatter chart: each kind's points from its two columns, round, named by their branch.
    let chart = part(&out.bytes, "xl/charts/chart1.xml");
    assert!(chart.contains("<c:scatterChart>") && !chart.contains("<c:barChart>"), "{chart}");
    for (across, up) in [("$B$3:$B$5", "$C$3:$C$5"), ("$D$3:$D$5", "$E$3:$E$5")] {
        let xval = format!("<c:xVal><c:numRef><c:f>'Chart data'!{across}</c:f>");
        let yval = format!("<c:yVal><c:numRef><c:f>'Chart data'!{up}</c:f>");
        assert!(chart.contains(&xval) && chart.contains(&yval), "{chart}");
    }
    assert_eq!(chart.matches(r#"<c:symbol val="circle"/>"#).count(), 2, "{chart}");
    assert!(["$A$3", "$A$4", "$A$5"].iter().all(|c| chart.contains(&format!("<c:tx><c:strRef><c:f>'Chart data'!{c}</c:f>"))), "{chart}");
    // Its scales in their formats, named by their fields; the kinds in a legend.
    assert!(chart.contains(r##"<c:axPos val="b"/>"##) && chart.contains(r##"<c:numFmt formatCode="#,##0" sourceLinked="0"/>"##), "{chart}");
    assert!(chart.contains(r##"<c:numFmt formatCode="#,##0.0" sourceLinked="0"/>"##) && chart.contains("<a:t>amount</a:t>"), "{chart}");
    assert!(chart.contains("<c:legend>"), "{chart}");
}

#[test]
fn xlsx_draws_a_chart_line_on_the_right_axis_beside_the_stacks_totals() {
    use reportcraft_model::{AggregateFn, ChartValue};
    let (mut r, rows) = sales_charts();
    if let Some(Content::Chart { line, .. }) = r.report_footer.elements.get_mut(1).map(|e| &mut e.content) {
        let format = Some(Format::Number { decimals: 0, grouping: true });
        *line = Some(Box::new(ChartValue { value: "kind".into(), function: Some(AggregateFn::Count), format }));
    }
    let doc = render_continuous(&r, &rows, &Datasets::new(), &Params::new(), &Cancel::default()).unwrap();
    let out = to_xlsx(&doc, &Cancel::default()).unwrap();
    // Its totals in a column after the stacks' (Sale, Rent, Total): the kinds counted.
    let sheet = part(&out.bytes, "xl/worksheets/sheet2.xml");
    let value = |cell: &str| {
        sheet
            .split(&format!(r#"<c r="{cell}""#))
            .nth(1)
            .and_then(|rest| rest.split("<v>").nth(1))
            .and_then(|v| v.split("</v>").next())
            .map(str::to_owned)
    };
    assert_eq!([value("E3"), value("E4"), value("E5")], [Some("3".into()), Some("1".into()), Some("1".into())], "{sheet}");
    // Bars, then lines: the stacks' totals on the bars' axes, the line on axes of its own.
    let chart = part(&out.bytes, "xl/charts/chart1.xml");
    assert_eq!(chart.matches("<c:lineChart>").count(), 2, "{chart}");
    let axes = |group: &str| group.split("<c:axId val=\"").skip(1).filter_map(|a| a.split('"').next()).map(str::to_owned).collect::<Vec<_>>();
    let (bars, line) = (&chart[..chart.find("</c:barChart>").unwrap()], &chart[chart.rfind("<c:lineChart>").unwrap()..]);
    let line = &line[..line.find("</c:lineChart>").unwrap()];
    assert!(line.contains("'Chart data'!$E$3:$E$5") && axes(line).iter().all(|a| !axes(bars).contains(a)), "{line}");
    // Its scale on the right in its format; the legend leaves the totals out and keeps the line.
    assert!(chart.contains(r##"<c:axPos val="r"/><c:numFmt formatCode="#,##0""##), "{chart}");
    assert!(
        chart.contains(r#"<c:legendEntry><c:idx val="2"/><c:delete val="1"/></c:legendEntry>"#) && !chart.contains(r#"<c:idx val="3"/><c:delete"#)
    );
}
