//! The live preview: the rendered pages, scaled to the panel's width, drawn from the same
//! `Document` the HTML, PDF and Office writers read.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use reportcraft_layout::{Document, Item, Pick, Shape};
use reportcraft_model::Align;

const MM_PER_PT: f32 = 25.4 / 72.0;
const PAGE_GAP_PX: f32 = 12.0;

fn colour(c: &str) -> Color32 {
    reportcraft_model::Color::parse(c).map_or(Color32::BLACK, |c| Color32::from_rgb(c.0, c.1, c.2))
}

/// The scale (pixels per millimetre) that fits a page in `width` pixels.
pub(crate) fn scale_for(doc: &Document, width: f32) -> f32 {
    if doc.width_mm > 0.0 { (width / doc.width_mm as f32).max(0.1) } else { 1.0 }
}

/// Draws the pages; returns what a click picked (a chart's bar, a cross-tab's heading), with
/// whether Ctrl (or Cmd) was held to add it to the others.
pub(crate) fn show(ui: &mut egui::Ui, doc: &Document) -> Option<(Pick, bool)> {
    ui.label(tf!("{n} page(s)", n = doc.pages.len()));
    let mut picked = None;
    // The scroll area keeps the panel's width: shrinking to the pages (drawn a little narrower than
    // the panel) would narrow the panel a little more every frame.
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let scale = scale_for(doc, ui.available_width() - 8.0);
        let (w, h) = (doc.width_mm as f32 * scale, doc.height_mm as f32 * scale);
        for page in &doc.pages {
            let (rect, response) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());
            let painter = ui.painter_at(rect);
            painter.rect(rect, CornerRadius::ZERO, Color32::WHITE, Stroke::new(1.0, Color32::from_gray(160)), StrokeKind::Outside);
            for it in &page.items {
                draw(&painter, rect.min, it, scale);
            }
            if let Some(at) = response.hover_pos()
                && let Some(pick) = pick_at(&page.items, rect.min, at, scale)
            {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    picked = Some((pick.clone(), ui.input(|i| i.modifiers.command)));
                }
            }
            ui.add_space(PAGE_GAP_PX);
        }
    });
    picked
}

/// What the topmost item under `at` picks: a wedge by its shape, anything else by its box (a
/// turned text's box turned with it).
pub(crate) fn pick_at(items: &[Item], origin: Pos2, at: Pos2, scale: f32) -> Option<&Pick> {
    let mm = |p: Pos2| ((p.x - origin.x) / scale, (p.y - origin.y) / scale);
    let (x, y) = mm(at);
    items.iter().rev().filter(|it| it.pick.is_some()).find_map(|it| {
        // The point turned back about the text's corner, to test it against the level box.
        let at = it.turn().map_or(at, |((px, py), a)| {
            let pivot = origin + Vec2::new(px as f32 * scale, py as f32 * scale);
            pivot + egui::emath::Rot2::from_angle(a as f32) * (at - pivot)
        });
        let inside = match &it.shape {
            Some(Shape::Polygon { points, .. }) => in_polygon(points, (f64::from(x), f64::from(y))),
            _ => item_rect(origin, it, scale).expand(1.0).contains(at),
        };
        inside.then_some(it.pick.as_ref()).flatten()
    })
}

/// Whether `(x, y)` is inside the polygon (even-odd rule).
fn in_polygon(points: &[[f64; 2]], (x, y): (f64, f64)) -> bool {
    // Each edge, from the previous corner (the last one for the first) to this one.
    let previous = points.last().into_iter().chain(points.iter());
    let mut inside = false;
    for (&[xj, yj], &[xi, yi]) in previous.zip(points.iter()) {
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
    }
    inside
}

fn item_rect(origin: Pos2, it: &Item, scale: f32) -> Rect {
    Rect::from_min_size(
        origin + Vec2::new(it.x_mm as f32 * scale, it.y_mm as f32 * scale),
        Vec2::new(it.width_mm as f32 * scale, it.height_mm as f32 * scale),
    )
}

fn draw(painter: &egui::Painter, origin: Pos2, it: &Item, scale: f32) {
    let rect = item_rect(origin, it, scale);
    if let Some(b) = it.style.background
        && it.shape.is_none()
    {
        painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(b.0, b.1, b.2));
    }
    match &it.shape {
        Some(Shape::Line { thickness_mm, color }) => {
            let end = origin + Vec2::new((it.x_mm + it.width_mm) as f32 * scale, (it.y_mm + it.height_mm) as f32 * scale);
            painter.line_segment([rect.min, end], Stroke::new((*thickness_mm as f32 * scale).max(0.5), colour(color)));
        }
        Some(Shape::Rect { border_mm, border_color, fill }) => {
            let fill = fill.as_deref().map_or(Color32::TRANSPARENT, colour);
            let stroke = if *border_mm > 0.0 { Stroke::new((*border_mm as f32 * scale).max(0.5), colour(border_color)) } else { Stroke::NONE };
            painter.rect(rect, CornerRadius::ZERO, fill, stroke, StrokeKind::Middle);
        }
        Some(Shape::Barcode { columns, rows, quiet, modules }) => barcode(painter, rect, *columns, *rows, *quiet, modules),
        Some(Shape::Image { data, .. }) => {
            crate::pictures::paint(painter, rect, data);
        }
        Some(Shape::Polygon { points, fill }) => {
            // One mesh, a fan of triangles from the first corner: no edges inside the wedge, where
            // separately smoothed triangles would show seams.
            let mut mesh = egui::Mesh::default();
            let colour = colour(fill);
            for [x, y] in points {
                mesh.colored_vertex(origin + Vec2::new(*x as f32 * scale, *y as f32 * scale), colour);
            }
            let n = u32::try_from(points.len()).unwrap_or(0);
            for k in 1..n.saturating_sub(1) {
                mesh.add_triangle(0, k, k + 1);
            }
            painter.add(egui::Shape::mesh(mesh));
        }
        None => text(painter, rect, it, scale),
    }
}

fn text(painter: &egui::Painter, rect: Rect, it: &Item, scale: f32) {
    if it.text.is_empty() {
        return;
    }
    let size = (it.style.size_pt as f32 * MM_PER_PT * scale).max(1.0);
    let colour = it.style.color.map_or(Color32::BLACK, |c| Color32::from_rgb(c.0, c.1, c.2));
    if let Some((_, a)) = it.turn() {
        turned(painter, rect, it, (size, colour), a as f32);
        return;
    }
    // The text's line box is 1.2 × its size, from the item's top, as in the other writers.
    let top = rect.top() + size * 0.1;
    let (at, align) = match it.style.align {
        Align::Left => (Pos2::new(rect.left(), top), Align2::LEFT_TOP),
        Align::Center => (Pos2::new(rect.center().x, top), Align2::CENTER_TOP),
        Align::Right => (Pos2::new(rect.right(), top), Align2::RIGHT_TOP),
    };
    let font = FontId::proportional(size);
    let clipped = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    clipped.text(at, align, &it.text, font.clone(), colour);
    // No bold face in the default fonts: a second pass a hair to the right reads as bold.
    if it.style.bold {
        clipped.text(at + Vec2::new((size * 0.04).max(0.4), 0.0), align, &it.text, font, colour);
    }
}

/// A turned text, `a` radians counter-clockwise about its box's top corner on its side: laid out
/// as level text is in its box, then turned (egui turns clockwise, about the text's corner).
fn turned(painter: &egui::Painter, rect: Rect, it: &Item, (size, colour): (f32, Color32), a: f32) {
    let galley = painter.layout_no_wrap(it.text.clone(), FontId::proportional(size), colour);
    let w = galley.size().x;
    let (pivot_x, left) = match it.style.align {
        Align::Left => (rect.left(), rect.left()),
        Align::Center => (rect.center().x, rect.center().x - w / 2.0),
        Align::Right => (rect.right(), rect.right() - w),
    };
    let pivot = Pos2::new(pivot_x, rect.top());
    let corner = Pos2::new(left, rect.top() + size * 0.1);
    let turn = egui::emath::Rot2::from_angle(-a);
    let at = pivot + turn * (corner - pivot);
    // Bold as level text fakes it: a second pass a hair further along the line.
    if it.style.bold {
        let along = turn * Vec2::new((size * 0.04).max(0.4), 0.0);
        painter.add(egui::epaint::TextShape::new(at + along, galley.clone(), colour).with_angle(-a));
    }
    painter.add(egui::epaint::TextShape::new(at, galley, colour).with_angle(-a));
}

/// A barcode as the PDF writer draws it: linear codes stretched to the box, matrix codes square.
fn barcode(painter: &egui::Painter, rect: Rect, columns: usize, rows: usize, quiet: usize, modules: &str) {
    if columns == 0 || rows == 0 || modules.len() != columns.saturating_mul(rows) {
        return;
    }
    let span = (columns + 2 * quiet) as f32;
    let (w, h, sx, sy) = if rows == 1 {
        (rect.width(), rect.height(), rect.width() / span, rect.height())
    } else {
        let side = rect.width().min(rect.height());
        let unit = side / ((rows + 2 * quiet) as f32).max(span);
        (side, side, unit, unit)
    };
    painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(w, h)), CornerRadius::ZERO, Color32::WHITE);
    let ox = rect.left() + quiet as f32 * sx;
    let oy = rect.top() + if rows == 1 { 0.0 } else { quiet as f32 * sy };
    for (y, row) in modules.as_bytes().chunks(columns).enumerate() {
        for (x, m) in row.iter().enumerate() {
            if *m == b'1' {
                let r = Rect::from_min_size(Pos2::new(ox + x as f32 * sx, oy + y as f32 * sy), Vec2::new(sx, sy));
                painter.rect_filled(r, CornerRadius::ZERO, Color32::BLACK);
            }
        }
    }
}
