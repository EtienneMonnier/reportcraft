//! HTML writer: one absolutely positioned box per item, one sheet per page, printable as is.

use std::fmt::Write as _;

use reportcraft_model::Align;

use crate::{Document, Shape, color_is_valid};

/// The document as a standalone HTML page.
pub fn to_html(doc: &Document) -> String {
    let mut out = String::new();
    head(&mut out, doc, "");
    for page in &doc.pages {
        sheet(&mut out, page, doc, (false, &|_| String::new()), "");
    }
    out.push_str("</body></html>\n");
    out
}

/// The start of a page, up to its body: its title, and the style of its sheets, `css` last.
pub(crate) fn head(out: &mut String, doc: &Document, css: &str) {
    let _ = write!(
        out,
        "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>{}</title><style>\
         body{{margin:0;background:#e9e9e9;font-family:sans-serif}}\
         .page{{position:relative;background:#fff;margin:8mm auto;width:{w}mm;height:{h}mm;overflow:hidden}}\
         .item{{position:absolute;white-space:nowrap;overflow:hidden;line-height:1.2}}\
         @page{{size:{w}mm {h}mm;margin:0}}\
         @media print{{body{{background:none}}.page{{margin:0;break-after:page}}}}\
         {css}</style></head><body>\n",
        escape(&doc.title),
        w = doc.width_mm,
        h = doc.height_mm,
    );
}

/// What `sheet` adds to items: whether the sheet carries its own size (the views of an
/// interactive page differ), and the attributes of the item at an index (what a click on it
/// does), empty for none.
pub(crate) type Marks<'a> = (bool, &'a dyn Fn(usize) -> String);

/// One page of `doc` as a sheet: its shapes under its texts, then `extra`.
pub(crate) fn sheet(out: &mut String, page: &crate::Page, doc: &Document, (sized, marks): Marks<'_>, extra: &str) {
    if sized {
        let _ = writeln!(out, "<div class=\"page\" style=\"width:{}mm;height:{}mm\">", doc.width_mm, doc.height_mm);
    } else {
        out.push_str("<div class=\"page\">\n");
    }
    shapes(out, page, (doc.width_mm, doc.height_mm), marks);
    // A chart's frame holds its totals for other writers: its items draw it here.
    for (k, it) in page.items.iter().enumerate().filter(|(_, i)| i.shape.is_none() && !matches!(i.chart, Some(crate::ChartPart::Frame(_)))) {
        let align = match it.style.align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
        };
        // A turned text turns about the top corner on its side (CSS turns clockwise).
        let turn = it.turn().map_or_else(String::new, |(_, a)| format!(";transform:rotate({:.2}deg);transform-origin:{align} top", -a.to_degrees()));
        let attrs = marks(k);
        let class = if attrs.is_empty() { "item" } else { "item go" };
        let _ = writeln!(
            out,
            "<div class=\"{class}\" style=\"left:{:.2}mm;top:{:.2}mm;width:{:.2}mm;height:{:.2}mm;font-size:{:.1}pt;text-align:{align}{}{turn}\"{attrs}>{}</div>",
            it.x_mm,
            it.y_mm,
            it.width_mm,
            it.height_mm,
            it.style.size_pt,
            colours(it),
            escape(&it.text),
        );
    }
    out.push_str(extra);
    out.push_str("</div>\n");
}

/// The page's lines and rectangles as one SVG layer under the text, in millimetres.
fn shapes(out: &mut String, page: &crate::Page, (width, height): (f64, f64), marks: &dyn Fn(usize) -> String) {
    let drawn: Vec<(usize, &crate::Item, &Shape)> = page.items.iter().enumerate().filter_map(|(k, i)| i.shape.as_ref().map(|s| (k, i, s))).collect();
    if drawn.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "<svg class=\"shapes\" style=\"position:absolute;left:0;top:0;width:{width}mm;height:{height}mm\" viewBox=\"0 0 {width} {height}\" xmlns=\"http://www.w3.org/2000/svg\">"
    );
    for (k, it, shape) in drawn {
        match shape {
            Shape::Line { thickness_mm, color } if color_is_valid(color) => {
                let _ = writeln!(
                    out,
                    "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{color}\" stroke-width=\"{thickness_mm:.2}\"{}/>",
                    it.x_mm,
                    it.y_mm,
                    it.x_mm + it.width_mm,
                    it.y_mm + it.height_mm,
                    marks(k)
                );
            }
            Shape::Rect { border_mm, border_color, fill } if color_is_valid(border_color) && fill.as_deref().is_none_or(color_is_valid) => {
                let fill = fill.as_deref().unwrap_or("none");
                let stroke = if *border_mm > 0.0 { border_color.as_str() } else { "none" };
                let _ = writeln!(
                    out,
                    "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"{border_mm:.2}\"{}/>",
                    it.x_mm,
                    it.y_mm,
                    it.width_mm,
                    it.height_mm,
                    marks(k)
                );
            }
            Shape::Barcode { columns, rows, quiet, modules } => barcode(out, it, *columns, *rows, *quiet, modules),
            Shape::Polygon { points, fill } if color_is_valid(fill) => {
                let pts: Vec<String> = points.iter().map(|[x, y]| format!("{x:.2},{y:.2}")).collect();
                let _ = writeln!(out, "<polygon points=\"{}\" fill=\"{fill}\"{}/>", pts.join(" "), marks(k));
            }
            Shape::Image { format, data, .. } => {
                // The bytes were checked as a picture when laid out; base64 can't break the
                // attribute.
                let _ = writeln!(
                    out,
                    "<image x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" preserveAspectRatio=\"none\" href=\"data:{};base64,{}\"/>",
                    it.x_mm,
                    it.y_mm,
                    it.width_mm,
                    it.height_mm,
                    format.mime(),
                    reportcraft_core::base64::encode(&data.0)
                );
            }
            // A colour that isn't #rgb/#rrggbb never reaches the page.
            _ => {}
        }
    }
    out.push_str("</svg>\n");
}

/// A barcode on a white ground (its quiet zone included), dark modules as one path in module
/// units: runs of dark modules in a row become one rectangle.
fn barcode(out: &mut String, it: &crate::Item, columns: usize, rows: usize, quiet: usize, modules: &str) {
    if columns == 0 || rows == 0 || modules.len() != columns * rows {
        return;
    }
    let span = (columns + 2 * quiet) as f64;
    let (width, height, sx, sy) = if rows == 1 {
        (it.width_mm, it.height_mm, it.width_mm / span, it.height_mm)
    } else {
        let side = it.width_mm.min(it.height_mm);
        (side, side, side / ((rows + 2 * quiet) as f64).max(span), side / ((rows + 2 * quiet) as f64).max(span))
    };
    if !(width > 0.0 && height > 0.0) {
        return;
    }
    let _ = writeln!(out, "<rect x=\"{:.3}\" y=\"{:.3}\" width=\"{width:.3}\" height=\"{height:.3}\" fill=\"#ffffff\"/>", it.x_mm, it.y_mm);
    let (ox, oy) = (it.x_mm + quiet as f64 * sx, it.y_mm + if rows == 1 { 0.0 } else { quiet as f64 * sy });
    let mut d = String::new();
    for (y, row) in modules.as_bytes().chunks(columns).enumerate() {
        let mut x = 0;
        while x < columns {
            if row.get(x) == Some(&b'1') {
                let run = row.iter().skip(x).take_while(|&&c| c == b'1').count();
                let _ = write!(d, "M{x} {y}h{run}v1h-{run}z");
                x += run;
            } else {
                x += 1;
            }
        }
    }
    let _ = writeln!(out, "<path transform=\"translate({ox:.3} {oy:.3}) scale({sx:.5} {sy:.5})\" fill=\"#000000\" d=\"{d}\"/>");
}

pub(crate) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// The item's colour and background as CSS (colours are validated: `#rrggbb` only).
fn colours(it: &crate::Item) -> String {
    let mut css = String::new();
    if it.style.bold {
        css.push_str(";font-weight:bold");
    }
    if let Some(c) = it.style.color {
        css.push_str(&format!(";color:{c}"));
    }
    if let Some(b) = it.style.background {
        css.push_str(&format!(";background:{b}"));
    }
    css
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Item, Page};
    use reportcraft_model::TextStyle;

    #[test]
    fn turns_a_turned_text_about_the_top_corner_it_is_aligned_to() {
        let item = |align, angle| Item {
            x_mm: 1.0,
            y_mm: 2.0,
            width_mm: 10.0,
            height_mm: 3.0,
            style: TextStyle { align, ..TextStyle::default() },
            text: "2026-10-01".into(),
            shape: None,
            cell: None,
            pick: None,
            chart: None,
            angle,
        };
        let doc = Document {
            margin_mm: 0.0,
            title: "t".into(),
            width_mm: 50.0,
            height_mm: 50.0,
            pages: vec![Page { items: vec![item(Align::Right, Some(45.0)), item(Align::Left, Some(30.0)), item(Align::Center, None)] }],
            warnings: Vec::new(),
            locale: String::new(),
        };
        let html = to_html(&doc);
        // CSS turns clockwise: a turn counter-clockwise is a negative angle.
        assert!(html.contains("text-align:right;transform:rotate(-45.00deg);transform-origin:right top\""), "{html}");
        assert!(html.contains("transform:rotate(-30.00deg);transform-origin:left top"), "{html}");
        assert_eq!(html.matches("transform:").count(), 2, "a level text isn't turned: {html}");
    }

    #[test]
    fn escapes_text() {
        let doc = Document {
            margin_mm: 0.0,
            title: "<t>".into(),
            width_mm: 10.0,
            height_mm: 10.0,
            pages: vec![Page {
                items: vec![
                    Item {
                        x_mm: 0.0,
                        y_mm: 0.0,
                        width_mm: 1.0,
                        height_mm: 1.0,
                        style: TextStyle::default(),
                        text: "a<b&\"".into(),
                        shape: None,
                        cell: None,
                        pick: None,
                        chart: None,
                        angle: None,
                    },
                    Item {
                        x_mm: 0.0,
                        y_mm: 0.0,
                        width_mm: 5.0,
                        height_mm: 0.0,
                        style: TextStyle::default(),
                        text: String::new(),
                        shape: Some(Shape::Line { thickness_mm: 0.3, color: "red\"/><script>".into() }),
                        cell: None,
                        pick: None,
                        chart: None,
                        angle: None,
                    },
                    Item {
                        x_mm: 1.0,
                        y_mm: 2.0,
                        width_mm: 3.0,
                        height_mm: 4.0,
                        style: TextStyle::default(),
                        text: String::new(),
                        shape: Some(Shape::Rect { border_mm: 0.5, border_color: "#123".into(), fill: Some("#abcdef".into()) }),
                        cell: None,
                        pick: None,
                        chart: None,
                        angle: None,
                    },
                ],
            }],
            warnings: Vec::new(),
            locale: String::new(),
        };
        let html = to_html(&doc);
        assert!(html.contains("a&lt;b&amp;&quot;"));
        assert!(html.contains("<title>&lt;t&gt;</title>"));
        assert!(!html.contains("script") && !html.contains("<line"), "an invalid colour draws nothing");
        assert!(html.contains(r##"<rect x="1.00" y="2.00" width="3.00" height="4.00" fill="#abcdef" stroke="#123" stroke-width="0.50"/>"##));
    }
}
