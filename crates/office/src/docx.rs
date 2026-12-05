//! A laid-out report to a DOCX document that keeps its pages: one paragraph per line of text,
//! with an exact height that puts it where the layout did, and a tab stop per item (left, right
//! or centred, as the item is aligned). The result stays editable text in Word or WordCraft.
//!
//! A page whose lines overlap (a dashboard: a tall KPI total beside a slicer's lines) can't be a
//! flow of paragraphs, as each line would start below the last: its texts are frames instead
//! (`w:framePr`), each placed from the page's corner where the layout put it.

use docx_rs::{
    AlignmentType, Docx, LineSpacing, LineSpacingType, PageMargin, Paragraph, Pic, RelativeFromHType, RelativeFromVType, Run, RunFonts, Tab,
    TabLeaderType, TabValueType,
};
use reportcraft_core::{Cancel, Error, Result};
use reportcraft_layout::{Document, Item, Shape};
use reportcraft_model::{Align, Color};

use crate::pictures::{Pngs, barcode_picture, png_of};
use crate::{Output, page_lines, skipped_warning};

/// Twentieths of a point per millimetre.
const TWIPS_PER_MM: f64 = 1440.0 / 25.4;
/// The height of a line of text, as a multiple of its size (as the HTML and PDF writers use).
const LINE_HEIGHT: f64 = 1.2;
/// Millimetres per point.
const MM_PER_PT: f64 = 25.4 / 72.0;
/// How far the flow may push a line below its place before the page is written with frames: a
/// title set a little tight above its subtitle stays a flow of editable paragraphs.
const TOLERATED_SHIFT_MM: f64 = 2.0;
/// Room kept free above the bottom margin, so rounding never pushes a page's last line onto a
/// page of its own.
const BOTTOM_SLACK_MM: f64 = 3.0;

fn twips(mm: f64) -> i32 {
    (mm.max(0.0) * TWIPS_PER_MM).round().min(f64::from(i32::MAX)) as i32
}

/// Writes `doc` as DOCX, a page of the document per page of the report.
pub fn to_docx(doc: &Document, cancel: &Cancel) -> Result<Output> {
    let margin = doc.margin_mm.max(0.0);
    let page_w = u32::try_from(twips(doc.width_mm)).unwrap_or(0);
    let page_h = u32::try_from(twips(doc.height_mm)).unwrap_or(0);
    if page_w == 0 || page_h == 0 {
        return Err(Error::Invalid("DOCX: the page has no size".into()));
    }
    let arial = RunFonts::new().ascii("Arial").hi_ansi("Arial").cs("Arial").east_asia("Arial");
    let mut docx = Docx::new()
        .page_size(page_w, page_h)
        .page_margin(
            PageMargin::new()
                .top(twips(margin))
                .left(twips(margin))
                .right(twips(margin))
                .bottom(twips((margin - BOTTOM_SLACK_MM).max(0.0)))
                .header(0)
                .footer(0),
        )
        .default_fonts(arial)
        .default_size(20);
    let mut skipped = 0;
    let mut pngs = Pngs::new();
    for (n, page) in doc.pages.iter().enumerate() {
        cancel.check("the DOCX export")?;
        let (lines, _) = page_lines(&page.items);
        let (pictures, undrawn) = page_pictures(&page.items, n, &mut pngs);
        skipped += undrawn;
        let mut paragraphs = if overlaps(&lines, margin) {
            // An empty first paragraph holds the page break and the pictures; the texts float.
            let anchor = Paragraph::new().line_spacing(exact(0.1));
            std::iter::once(anchor).chain(lines.iter().flatten().map(|it| framed(it))).collect()
        } else {
            flow(&lines, margin)
        };
        if paragraphs.is_empty() {
            paragraphs.push(Paragraph::new().line_spacing(exact(1.0)));
        }
        // The page's pictures hang from its first paragraph, placed from the page's corner.
        if let Some(first) = paragraphs.first_mut() {
            for pic in pictures {
                *first = std::mem::take(first).add_run(Run::new().add_image(pic));
            }
        }
        for (i, p) in paragraphs.into_iter().enumerate() {
            docx = docx.add_paragraph(if i == 0 && n > 0 { p.page_break_before(true) } else { p });
        }
    }
    let mut xml = docx.build();
    xml.document = behind_text(&xml.document);
    let mut buffer = std::io::Cursor::new(Vec::new());
    xml.pack(&mut buffer).map_err(|e| Error::Invalid(format!("DOCX: {e}")))?;
    Ok(Output { bytes: buffer.into_inner(), warnings: skipped_warning(skipped, "DOCX") })
}

/// The height of a line of text of `size_pt`.
fn text_height(size_pt: f64) -> f64 {
    size_pt * LINE_HEIGHT * MM_PER_PT
}

/// Whether a flow of paragraphs would push a line of the page well below its place, because the
/// lines before it end lower than it starts.
fn overlaps(lines: &[Vec<&Item>], margin: f64) -> bool {
    let mut bottom = margin;
    for line in lines {
        let top = line.first().map_or(bottom, |it| it.y_mm);
        if bottom - top > TOLERATED_SHIFT_MM {
            return true;
        }
        bottom = bottom.max(top) + text_height(line.iter().map(|it| it.style.size_pt).fold(1.0, f64::max));
    }
    false
}

/// The page's lines as paragraphs, one below the other.
fn flow(lines: &[Vec<&Item>], margin: f64) -> Vec<Paragraph> {
    let mut bottom = margin;
    lines
        .iter()
        .map(|line| {
            // The line's text sits at the bottom of its paragraph: the paragraph ends one text
            // line below the items' top.
            let height = text_height(line.iter().map(|it| it.style.size_pt).fold(1.0, f64::max));
            let top = line.first().map_or(bottom, |it| it.y_mm);
            let end = (top + height).max(bottom + height);
            let paragraph_height = end - bottom;
            bottom = end;
            line_paragraph(line, margin, paragraph_height)
        })
        .collect()
}

/// One text as a frame at its place on the page, as wide as its box and at least one line high.
fn framed(it: &Item) -> Paragraph {
    let height = text_height(it.style.size_pt);
    let align = match it.style.align {
        Align::Left => AlignmentType::Left,
        Align::Center => AlignmentType::Center,
        Align::Right => AlignmentType::Right,
    };
    Paragraph::new()
        .line_spacing(exact(height))
        .widow_control(false)
        .align(align)
        .frame_x(twips(it.x_mm))
        .frame_y(twips(it.y_mm))
        .frame_width(u32::try_from(twips(it.width_mm.max(1.0))).unwrap_or(1))
        .frame_height(u32::try_from(twips(it.height_mm.max(height))).unwrap_or(1))
        .h_rule("atLeast")
        .h_anchor("page")
        .v_anchor("page")
        .wrap("around")
        .add_run(run_of(it))
}

/// An item's text as a run, in its size, weight and colour.
fn run_of(it: &Item) -> Run {
    let mut run = Run::new().size((it.style.size_pt * 2.0).round().clamp(2.0, 3_276.0) as usize).add_text(it.text.replace(['\n', '\r'], " "));
    if it.style.bold {
        run = run.bold();
    }
    if let Some(c) = it.style.color {
        run = run.color(c.hex());
    }
    run
}

/// An exact line height, no space before or after.
fn exact(height_mm: f64) -> LineSpacing {
    LineSpacing::new().line_rule(LineSpacingType::Exact).line(twips(height_mm).max(1)).before(0).after(0)
}

/// Where an item's tab stop is (twips from the left margin) and what kind it is.
fn tab_of(it: &Item, margin: f64) -> (i32, TabValueType) {
    match it.style.align {
        Align::Left => (twips(it.x_mm - margin), TabValueType::Left),
        Align::Center => (twips(it.x_mm + it.width_mm / 2.0 - margin), TabValueType::Center),
        Align::Right => (twips(it.x_mm + it.width_mm - margin), TabValueType::Right),
    }
}

/// One line of text: its items on tab stops, in the order of their stops.
fn line_paragraph(line: &[&Item], margin: f64, height_mm: f64) -> Paragraph {
    let mut stops: Vec<(i32, TabValueType, &Item)> = line
        .iter()
        .map(|it| {
            let (pos, kind) = tab_of(it, margin);
            (pos, kind, *it)
        })
        .collect();
    stops.sort_by_key(|(pos, ..)| *pos);
    let mut p = Paragraph::new().line_spacing(exact(height_mm)).widow_control(false).align(AlignmentType::Left);
    let tabs: Vec<Tab> = stops
        .iter()
        .filter(|(pos, ..)| *pos > 0)
        .map(|(pos, kind, _)| Tab::new().val(*kind).leader(TabLeaderType::None).pos(usize::try_from(*pos).unwrap_or(0)))
        .collect();
    if !tabs.is_empty() {
        p = p.tabs(&tabs);
    }
    for (pos, kind, it) in stops {
        let starts_at_margin = pos <= 0 && kind == TabValueType::Left;
        if !starts_at_margin {
            p = p.add_run(Run::new().add_tab());
        }
        // The background is a picture behind the whole box (see `page_pictures`).
        p = p.add_run(run_of(it));
    }
    p
}

/// English Metric Units per millimetre (DrawingML positions and sizes).
const EMU_PER_MM: f64 = 36_000.0;

fn emu(mm: f64) -> i32 {
    (mm * EMU_PER_MM).round().clamp(0.0, f64::from(i32::MAX)) as i32
}

/// A picture placed at `x`, `y` (millimetres from the page's corner), `w` × `h` millimetres.
fn placed(png: Vec<u8>, px: (u32, u32), x: f64, y: f64, w: f64, h: f64, id: String) -> Pic {
    let (w, h) = (w.max(0.05), h.max(0.05));
    Pic::new_with_dimensions(png, px.0, px.1)
        .id(id)
        .size(u32::try_from(emu(w)).unwrap_or(1), u32::try_from(emu(h)).unwrap_or(1))
        .floating()
        .overlapping()
        .relative_from_h(RelativeFromHType::Page)
        .relative_from_v(RelativeFromVType::Page)
        .offset_x(emu(x))
        .offset_y(emu(y))
}

/// The pictures drawn behind a page's text: each element's background, lines, boxes,
/// barcodes and images, in the page's order. Also how many shapes couldn't be drawn (diagonal lines).
fn page_pictures(items: &[Item], page: usize, pngs: &mut Pngs) -> (Vec<Pic>, usize) {
    let mut pics = Vec::new();
    let mut undrawn = 0;
    let add = |png: Vec<u8>, px: (u32, u32), x: f64, y: f64, w: f64, h: f64, pics: &mut Vec<Pic>| {
        let id = format!("rIdReportCraft{page}x{}", pics.len());
        pics.push(placed(png, px, x, y, w, h, id));
    };
    let solid = |c: Color| crate::png::solid(c.0, c.1, c.2);
    for it in items {
        let (x, y, w, h) = (it.x_mm, it.y_mm, it.width_mm, it.height_mm);
        if let Some(b) = it.style.background
            && it.shape.is_none()
        {
            add(solid(b), (1, 1), x, y, w, h, &mut pics);
        }
        match &it.shape {
            None => {}
            Some(Shape::Line { thickness_mm, color }) => match Color::parse(color) {
                Some(c) if h.abs() < 1e-9 => add(solid(c), (1, 1), x, y - thickness_mm / 2.0, w, *thickness_mm, &mut pics),
                Some(c) if w.abs() < 1e-9 => add(solid(c), (1, 1), x - thickness_mm / 2.0, y, *thickness_mm, h, &mut pics),
                _ => undrawn += 1,
            },
            Some(Shape::Rect { border_mm, border_color, fill }) => {
                if let Some(f) = fill.as_deref().and_then(Color::parse) {
                    add(solid(f), (1, 1), x, y, w, h, &mut pics);
                }
                match Color::parse(border_color) {
                    Some(c) if *border_mm > 0.0 => {
                        let t = *border_mm;
                        add(solid(c), (1, 1), x - t / 2.0, y - t / 2.0, w + t, t, &mut pics);
                        add(solid(c), (1, 1), x - t / 2.0, y + h - t / 2.0, w + t, t, &mut pics);
                        add(solid(c), (1, 1), x - t / 2.0, y - t / 2.0, t, h + t, &mut pics);
                        add(solid(c), (1, 1), x + w - t / 2.0, y - t / 2.0, t, h + t, &mut pics);
                    }
                    Some(_) => {}
                    None => undrawn += 1,
                }
            }
            Some(Shape::Polygon { points, fill }) => match (Color::parse(fill), polygon_picture(points, x, y, w, h)) {
                (Some(c), Some((px, inside))) => {
                    let png = crate::png::rgba(px.0, px.1, |i, j| inside(i, j).then_some([c.0, c.1, c.2]));
                    add(png, px, x, y, w, h, &mut pics);
                }
                _ => undrawn += 1,
            },
            Some(Shape::Image { .. }) => match png_of(it, pngs) {
                Some((png, size)) => add(png.to_vec(), size, x, y, w, h, &mut pics),
                None => undrawn += 1,
            },
            Some(Shape::Barcode { columns, rows, quiet, modules }) => match barcode_picture(*columns, *rows, *quiet, modules, w, h) {
                Some(b) => add(b.png, b.pixels, x, y, b.width_mm, b.height_mm, &mut pics),
                None => undrawn += 1,
            },
        }
    }
    (pics, undrawn)
}

/// Several pixels per module, so a viewer's smoothing never blurs a module away.
/// A polygon's box as pixels (8 per millimetre, at most 1,600 a side) and which pixels it covers.
#[allow(clippy::type_complexity)]
fn polygon_picture(points: &[[f64; 2]], x: f64, y: f64, w: f64, h: f64) -> Option<((u32, u32), Box<dyn Fn(u32, u32) -> bool + '_>)> {
    if points.len() < 3 || !(w > 0.0 && h > 0.0) {
        return None;
    }
    let per_mm = (1_600.0 / w.max(h)).min(8.0);
    let (pw, ph) = ((w * per_mm).ceil().max(1.0) as u32, (h * per_mm).ceil().max(1.0) as u32);
    let inside = move |i: u32, j: u32| {
        // The pixel's centre, in millimetres on the page; even-odd crossing count.
        let (px, py) = (x + (f64::from(i) + 0.5) / per_mm, y + (f64::from(j) + 0.5) / per_mm);
        let mut crossing = false;
        let n = points.len();
        for k in 0..n {
            let ([x1, y1], [x2, y2]) = (points[k], points[(k + 1) % n]);
            if (y1 > py) != (y2 > py) && px < x1 + (py - y1) * (x2 - x1) / (y2 - y1) {
                crossing = !crossing;
            }
        }
        crossing
    };
    Some(((pw, ph), Box::new(inside)))
}

/// The page pictures go behind the text and don't push it aside, and every drawing gets its own
/// id (docx-rs writes `behindDoc="0"`, square wrapping and `id="1"` for each).
fn behind_text(document: &[u8]) -> Vec<u8> {
    let xml = String::from_utf8_lossy(document)
        .replace(r#"behindDoc="0""#, r#"behindDoc="1""#)
        .replace(r#"<wp:wrapSquare wrapText="bothSides" />"#, "<wp:wrapNone />");
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml.as_str();
    let mut next = 1;
    while let Some(at) = rest.find(r#"<wp:docPr id=""#) {
        let (before, after) = rest.split_at(at);
        out.push_str(before);
        let skip = after.find('"').map_or(0, |q| q + 1);
        let close = after.get(skip..).and_then(|a| a.find('"')).map_or(skip, |c| skip + c);
        out.push_str(&format!(r#"<wp:docPr id="{next}"#));
        next += 1;
        rest = after.get(close..).unwrap_or_default();
    }
    out.push_str(rest);
    out.into_bytes()
}
