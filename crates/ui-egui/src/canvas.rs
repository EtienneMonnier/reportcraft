//! The banded canvas: every band of the report, in print order, at its height, each element in
//! its box with what it shows (`[field]`, `SUM([amount])`, `=formula`…). Elements are selected
//! by a click (Shift or Ctrl+click adds or takes one away, a rectangle dragged over the canvas
//! takes those it touches), moved by dragging (into another band too; a selection of several moves
//! together, each in its band) and resized by the handle at their bottom-right corner; a band's height is dragged by its bottom edge; fields dragged from the
//! field list are dropped into a band. The canvas only reports what happened ([`Event`]); the
//! designer turns it into engine commands.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use reportcraft_model::{AggregateFn, Content, Element, Report};

/// Height of the strip naming a band, in pixels.
const LABEL_PX: f32 = 18.0;
const GAP_PX: f32 = 6.0;
const HANDLE_PX: f32 = 7.0;
/// Positions and sizes snap to this many millimetres.
pub(crate) const SNAP_MM: f64 = 0.5;

/// Something dragged from the field list.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FieldDrop {
    /// A column of the data, or a named formula (both are fields).
    Field(String),
    Parameter(String),
}

impl FieldDrop {
    /// The element it becomes when dropped at `x`, `y` (millimetres in the band).
    pub(crate) fn element(&self, x_mm: f64, y_mm: f64) -> Element {
        let content = match self {
            FieldDrop::Field(f) => Content::Field { field: f.clone() },
            FieldDrop::Parameter(p) => Content::Parameter { name: p.clone() },
        };
        Element {
            x_mm,
            y_mm,
            width_mm: 35.0,
            height_mm: 5.0,
            style: Default::default(),
            content,
            format: None,
            visible_if: None,
            color_formula: None,
            background_formula: None,
            can_grow: false,
            flow: None,
            bold_if: None,
        }
    }
}

/// What the person did on the canvas this frame.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Event {
    /// An element clicked; `add`: with Shift or Ctrl, it joins the selection or leaves it.
    Select {
        band: String,
        index: usize,
        add: bool,
    },
    /// The elements a rectangle dragged over the canvas touches; `add`: with Shift or Ctrl, they
    /// join the selection.
    SelectMany {
        items: Vec<(String, usize)>,
        add: bool,
    },
    /// A click on the canvas outside every element and band name.
    ClearSelection,
    SelectBand(String),
    /// The selected elements dragged together by `dx`, `dy` millimetres (each stays in its band).
    MoveMany {
        dx_mm: f64,
        dy_mm: f64,
    },
    /// An element dragged to `x`, `y` (millimetres) in `to` (its own band or another).
    Move {
        band: String,
        index: usize,
        to: String,
        x_mm: f64,
        y_mm: f64,
    },
    Resize {
        band: String,
        index: usize,
        width_mm: f64,
        height_mm: f64,
    },
    Drop {
        band: String,
        x_mm: f64,
        y_mm: f64,
        what: FieldDrop,
    },
    /// A band's bottom edge dragged: its new height, never above its lowest element's bottom.
    BandHeight {
        band: String,
        height_mm: f64,
    },
}

/// A drag in progress: the element and how far it has gone, in pixels.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Drag {
    band: String,
    index: usize,
    resize: bool,
    /// The whole selection moves with it.
    group: bool,
    offset: Vec2,
}

/// The elements selected on the canvas, by band and index.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Selection<'a> {
    pub(crate) items: &'a [(String, usize)],
}

impl Selection<'_> {
    fn has(&self, band: &str, index: usize) -> bool {
        self.items.iter().any(|(b, i)| b == band && *i == index)
    }
}

/// The canvas's own state between frames.
#[derive(Debug, Default)]
pub(crate) struct State {
    drag: Option<Drag>,
    /// A band's bottom edge being dragged: the band and how far it has gone, in pixels.
    band_drag: Option<(String, f32)>,
    /// Where each band was drawn last frame (screen pixels), by name.
    pub(crate) band_rects: Vec<(String, Rect)>,
    /// The selection rectangle being dragged over the canvas (screen pixels).
    marquee: Option<Rect>,
}

/// What an element shows on the canvas.
pub(crate) fn label(content: &Content) -> String {
    match content {
        Content::Text { text } => text.clone(),
        Content::Field { field } => format!("[{field}]"),
        Content::Aggregate { function, field } => format!("{}([{field}])", aggregate_name(*function)),
        Content::Parameter { name } => format!("PARAM(\"{name}\")"),
        Content::Formula { expression } => format!("={}", expression.trim_start_matches('=')),
        Content::PageNumber => "page N / M".into(),
        Content::RefreshedAt => "refreshed at".into(),
        Content::PrintedAt => "printed at".into(),
        Content::Line { .. } | Content::Rect { .. } => String::new(),
        Content::Barcode { symbology, field, text, .. } => {
            format!("{symbology:?}: {}", field.as_ref().map_or_else(|| text.clone().unwrap_or_default(), |f| format!("[{f}]")))
        }
        Content::Subreport { dataset, .. } => format!("subreport over `{dataset}`"),
        Content::Image { field: Some(f), .. } => format!("{}: [{f}]", tl!("Image")),
        Content::Image { .. } => tl!("Image").to_owned(),
        Content::Crosstab { rows, columns, value, function, more_values, .. } => {
            let more = more_values.iter().map(|v| format!(", {}([{}])", aggregate_name(v.function.unwrap_or(*function)), v.value));
            format!("{}: {}([{value}]){} / [{rows}] × [{columns}]", tl!("Cross-tab"), aggregate_name(*function), more.collect::<String>())
        }
        Content::Slicer { field, .. } => format!("{}: [{field}]", tl!("Filter control")),
        Content::Kpi { value, function, label, .. } => match label {
            Some(l) if !l.trim().is_empty() => format!("{}: {l} = {}([{value}])", tl!("KPI tile"), aggregate_name(*function)),
            _ => format!("{}: {}([{value}])", tl!("KPI tile"), aggregate_name(*function)),
        },
        Content::Chart { chart, category, value, more_values, function, series, line, x, .. } => {
            let kind = match chart {
                reportcraft_model::ChartKind::Bar => tl!("Bar chart"),
                reportcraft_model::ChartKind::Line => tl!("Line chart"),
                reportcraft_model::ChartKind::Pie => tl!("Pie chart"),
                reportcraft_model::ChartKind::Scatter => tl!("Scatter chart"),
            };
            let pie = matches!(chart, reportcraft_model::ChartKind::Pie | reportcraft_model::ChartKind::Scatter);
            let more = if pie { &[][..] } else { more_values.as_slice() };
            let values: Vec<String> = std::iter::once(value).chain(more).map(|v| format!("[{v}]")).collect();
            let values = values.join(", ");
            // A scatter's value across beside its value up.
            let values = match x.as_ref().filter(|_| *chart == reportcraft_model::ChartKind::Scatter) {
                Some(x) => format!("{values}) × {}([{}]", aggregate_name(x.function.unwrap_or(*function)), x.value),
                None => values,
            };
            let split = series.as_deref().filter(|_| *chart == reportcraft_model::ChartKind::Scatter || (!pie && more.is_empty()));
            let mut label = match split {
                Some(s) => format!("{kind}: {}({values}) / [{category}], [{s}]", aggregate_name(*function)),
                None => format!("{kind}: {}({values}) / [{category}]", aggregate_name(*function)),
            };
            // The line on the right scale.
            if let Some(line) = line.as_ref().filter(|_| !pie) {
                label.push_str(&format!(" + {}([{}])", aggregate_name(line.function.unwrap_or(*function)), line.value));
            }
            label
        }
    }
}

pub(crate) fn aggregate_name(f: AggregateFn) -> &'static str {
    match f {
        AggregateFn::Sum => "SUM",
        AggregateFn::Count => "COUNT",
        AggregateFn::Avg => "AVERAGE",
        AggregateFn::Min => "MIN",
        AggregateFn::Max => "MAX",
    }
}

/// A band's human name (`groups[0].header` → `Group 1 header (branch)`).
pub(crate) fn band_title(report: &Report, name: &str) -> String {
    let group = |i: &str| i.parse::<usize>().ok().and_then(|i| report.groups.get(i).map(|g| (i + 1, g.field.clone())));
    if let Some(rest) = name.strip_prefix("groups[")
        && let Some((i, part)) = rest.split_once("].")
        && let Some((n, field)) = group(i)
    {
        let template = if part == "header" { "Group {n} header ({field})" } else { "Group {n} footer ({field})" };
        return tf!(template, n = n, field = field);
    }
    match name {
        "report_header" => tl!("Report header"),
        "page_header" => tl!("Page header"),
        "detail" => tl!("Detail"),
        "page_footer" => tl!("Page footer"),
        "report_footer" => tl!("Report footer"),
        other => other,
    }
    .to_owned()
}

fn colour(c: &str) -> Color32 {
    reportcraft_model::Color::parse(c).map_or(Color32::BLACK, |c| Color32::from_rgb(c.0, c.1, c.2))
}

/// A distance in millimetres snapped to the grid (negative stays negative).
pub(crate) fn snap_delta(v: f64) -> f64 {
    (v / SNAP_MM).round() * SNAP_MM
}

/// `v` millimetres snapped to the grid, never negative.
pub(crate) fn snap(v: f64) -> f64 {
    ((v / SNAP_MM).round() * SNAP_MM).max(0.0)
}

/// The least height a band can be dragged to (mm): the bottom of its lowest element, so that
/// dragging never leaves an element hanging below its band.
pub(crate) fn least_band_height(band: &reportcraft_model::Band) -> f64 {
    let lowest = band.elements.iter().map(|e| e.y_mm + e.height_mm.max(0.0)).fold(0.0_f64, f64::max);
    if lowest.is_finite() { (lowest / SNAP_MM).ceil() * SNAP_MM } else { 0.0 }
}

/// The height a band's bottom edge dragged by `dy_px` gives it (mm), snapped, never below
/// [`least_band_height`].
pub(crate) fn dragged_band_height(band: &reportcraft_model::Band, dy_px: f32, zoom: f32) -> f64 {
    let zoom = if zoom > 0.0 { zoom } else { 1.0 };
    snap(band.height_mm + f64::from(dy_px / zoom)).max(least_band_height(band))
}

/// How wide the bands are drawn (mm): the page's body; a page fitted to its content grows with
/// elements placed past it, and keeps the paper's body as room to place more.
pub(crate) fn canvas_width(report: &Report) -> f64 {
    let body = report.page.body_width();
    if report.page.fit_to_content { report.content_right_mm().map_or(body, |right| right.max(body)) } else { body }
}

/// Draws the canvas; returns what the person did this frame.
pub(crate) fn show(ui: &mut egui::Ui, report: &Report, zoom: f32, selected: Selection<'_>, state: &mut State) -> Vec<Event> {
    let width_mm = canvas_width(report) as f32;
    let bands = report.bands();
    let mut events = Vec::new();
    egui::ScrollArea::both().show(ui, |ui| {
        let height: f32 = bands.iter().map(|(_, b)| LABEL_PX + (b.height_mm as f32 * zoom).max(2.0) + GAP_PX).sum();
        let (area, _) = ui.allocate_exact_size(Vec2::new(width_mm * zoom + 2.0, height.max(1.0)), Sense::hover());
        let painter = ui.painter_at(area);
        // The canvas's background, under everything else: a click there clears the selection, a
        // drag draws the selection rectangle.
        let background = ui.interact(area, ui.make_persistent_id("canvas-background"), Sense::click_and_drag());
        // Band rectangles first: drops and moves land in the band under the pointer.
        let mut rects: Vec<(String, Rect)> = Vec::with_capacity(bands.len());
        let mut y = area.top();
        for (name, band) in &bands {
            let label_rect = Rect::from_min_size(Pos2::new(area.left(), y), Vec2::new(width_mm * zoom, LABEL_PX));
            if ui.interact(label_rect, ui.make_persistent_id(("band", name.as_str())), Sense::click()).clicked() {
                events.push(Event::SelectBand(name.clone()));
            }
            painter.text(
                label_rect.left_top() + Vec2::new(0.0, 2.0),
                Align2::LEFT_TOP,
                band_title(report, name),
                FontId::proportional(12.0),
                ui.visuals().strong_text_color(),
            );
            y += LABEL_PX;
            // A band whose edge is being dragged is drawn at its new height; the bands below follow.
            let height_mm = match state.band_drag.as_ref().filter(|(b, _)| b == name) {
                Some((_, dy)) => dragged_band_height(band, *dy, zoom),
                None => band.height_mm,
            };
            let band_rect = Rect::from_min_size(Pos2::new(area.left(), y), Vec2::new(width_mm * zoom, (height_mm as f32 * zoom).max(2.0)));
            painter.rect(band_rect, CornerRadius::ZERO, Color32::WHITE, Stroke::new(1.0, Color32::from_gray(170)), StrokeKind::Inside);
            band_edge(ui, (name, band), band_rect, zoom, state, &mut events);
            rects.push((name.clone(), band_rect));
            y += band_rect.height() + GAP_PX;
        }
        state.band_rects.clone_from(&rects);
        let band_at = |p: Pos2| rects.iter().find(|(_, r)| r.expand2(Vec2::new(0.0, GAP_PX / 2.0)).contains(p)).map(|(n, r)| (n.clone(), *r));
        for ((name, band), (_, band_rect)) in bands.iter().zip(&rects) {
            let frame = Frame { painter: &painter, band_rect: *band_rect, zoom, selected, band_at: &band_at };
            for (i, el) in band.elements.iter().enumerate() {
                element(ui, &frame, (name, i, el), state, &mut events);
            }
        }
        marquee(ui, &painter, &background, (&bands, &rects), zoom, state, &mut events);
        // A field dropped from the field list.
        if egui::DragAndDrop::has_payload_of_type::<FieldDrop>(ui.ctx()) {
            let pointer = ui.ctx().pointer_interact_pos();
            if let Some((_, r)) = pointer.and_then(band_at) {
                painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(2.0, Color32::from_rgb(0x1e, 0x6f, 0xd9)), StrokeKind::Inside);
            }
            if ui.input(|i| i.pointer.any_released())
                && let Some(p) = pointer
                && let Some((band, r)) = band_at(p)
                && let Some(what) = egui::DragAndDrop::take_payload::<FieldDrop>(ui.ctx())
            {
                events.push(Event::Drop {
                    band,
                    x_mm: snap(f64::from((p.x - r.left()) / zoom)),
                    y_mm: snap(f64::from((p.y - r.top()) / zoom)),
                    what: (*what).clone(),
                });
            }
        }
    });
    events
}

/// A band and its name, as `Report::bands` lists them.
type NamedBand<'a> = (String, &'a reportcraft_model::Band);

/// The selection rectangle: dragged over the canvas's background, it selects the elements it
/// touches; a click there clears the selection.
fn marquee(
    ui: &egui::Ui,
    painter: &egui::Painter,
    background: &egui::Response,
    (bands, rects): (&[NamedBand<'_>], &[(String, Rect)]),
    zoom: f32,
    state: &mut State,
    events: &mut Vec<Event>,
) {
    let add = ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl);
    if background.clicked() && !add {
        events.push(Event::ClearSelection);
    }
    if background.dragged() {
        state.marquee = ui.input(|i| match (i.pointer.press_origin(), i.pointer.interact_pos()) {
            (Some(from), Some(to)) => Some(Rect::from_two_pos(from, to)),
            _ => None,
        });
    }
    if let Some(r) = state.marquee {
        let blue = Color32::from_rgb(0x1e, 0x6f, 0xd9);
        painter.rect(r, CornerRadius::ZERO, blue.gamma_multiply(0.12), Stroke::new(1.0, blue), StrokeKind::Inside);
    }
    if background.drag_stopped()
        && let Some(r) = state.marquee.take()
    {
        let mut items = Vec::new();
        for ((name, band), (_, band_rect)) in bands.iter().zip(rects) {
            for (i, el) in band.elements.iter().enumerate() {
                if element_rect(band_rect.min, el, zoom).intersects(r) {
                    items.push((name.clone(), i));
                }
            }
        }
        events.push(Event::SelectMany { items, add });
    }
}

/// A band's bottom edge: dragged up or down, it sets the band's height. Its grip lies over the
/// gap below the band, so the elements at the band's bottom keep their own drag.
fn band_edge(
    ui: &egui::Ui,
    (name, band): (&String, &reportcraft_model::Band),
    band_rect: Rect,
    zoom: f32,
    state: &mut State,
    events: &mut Vec<Event>,
) {
    let grip = Rect::from_x_y_ranges(band_rect.x_range(), band_rect.bottom() - 1.0..=band_rect.bottom() + GAP_PX - 1.0);
    let r = ui.interact(grip, ui.make_persistent_id(("band-edge", name.as_str())), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
    let dragging = state.band_drag.as_ref().is_some_and(|(b, _)| b == name);
    if r.hovered() || dragging {
        let colour = Color32::from_rgb(0x1e, 0x6f, 0xd9);
        ui.painter().line_segment([band_rect.left_bottom(), band_rect.right_bottom()], Stroke::new(2.0, colour));
    }
    if r.dragged() {
        let before = state.band_drag.as_ref().filter(|_| dragging).map_or(0.0, |(_, dy)| *dy);
        let dy = dragged_by(ui, Vec2::new(0.0, before + r.drag_delta().y)).y;
        state.band_drag = Some((name.clone(), dy));
    }
    if r.drag_stopped()
        && let Some((b, dy)) = state.band_drag.take()
        && &b == name
    {
        let height_mm = dragged_band_height(band, dy, zoom);
        if (height_mm - band.height_mm).abs() > 1e-9 {
            events.push(Event::BandHeight { band: b, height_mm });
        }
    }
}

/// What every element of a band is drawn with.
struct Frame<'a> {
    painter: &'a egui::Painter,
    band_rect: Rect,
    zoom: f32,
    selected: Selection<'a>,
    band_at: &'a dyn Fn(Pos2) -> Option<(String, Rect)>,
}

/// One element: drawn where it is (or where it is being dragged), with its click, drag and
/// resize interactions.
fn element(ui: &egui::Ui, f: &Frame<'_>, (name, i, el): (&String, usize, &Element), state: &mut State, events: &mut Vec<Event>) {
    let Frame { painter, band_rect, zoom, selected, band_at } = *f;
    let home = element_rect(band_rect.min, el, zoom);
    let is_selected = selected.has(name, i);
    let mut rect = home;
    if let Some(d) = state.drag.as_ref() {
        let own = d.band == *name && d.index == i;
        if own && d.resize {
            rect.max += d.offset;
        } else if own || (d.group && !d.resize && is_selected) {
            // The dragged element, or one of the selection moving with it.
            rect = rect.translate(d.offset);
        }
    }
    draw_element(painter, el, rect, zoom, is_selected);
    let response = ui.interact(home.expand(2.0), ui.make_persistent_id(("element", name.as_str(), i)), Sense::click_and_drag());
    let add = ui.input(|i| i.modifiers.shift || i.modifiers.command || i.modifiers.ctrl);
    if response.clicked() {
        events.push(Event::Select { band: name.clone(), index: i, add });
    } else if response.drag_started() && !is_selected {
        // Dragging an element outside the selection selects it; one inside moves the selection.
        events.push(Event::Select { band: name.clone(), index: i, add: false });
    }
    if response.dragged() {
        let group = is_selected && selected.items.len() > 1;
        let d = state.drag.get_or_insert_with(|| Drag { band: name.clone(), index: i, resize: false, group, offset: Vec2::ZERO });
        d.offset = dragged_by(ui, d.offset + response.drag_delta());
    }
    if response.drag_stopped()
        && let Some(d) = state.drag.take()
    {
        if d.group {
            events.push(Event::MoveMany { dx_mm: snap_delta(f64::from(d.offset.x / zoom)), dy_mm: snap_delta(f64::from(d.offset.y / zoom)) });
        } else {
            let moved = home.translate(d.offset);
            let (to, target) = response.interact_pointer_pos().and_then(band_at).unwrap_or((name.clone(), band_rect));
            events.push(Event::Move {
                band: name.clone(),
                index: i,
                to,
                x_mm: snap(f64::from((moved.left() - target.left()) / zoom)),
                y_mm: snap(f64::from((moved.top() - target.top()) / zoom)),
            });
        }
    }
    // The resize handle: on a selection of one only.
    if is_selected && selected.items.len() == 1 {
        let handle = Rect::from_center_size(rect.right_bottom(), Vec2::splat(HANDLE_PX));
        painter.rect_filled(handle, CornerRadius::ZERO, Color32::from_rgb(0x1e, 0x6f, 0xd9));
        let r = ui.interact(
            Rect::from_center_size(home.right_bottom(), Vec2::splat(HANDLE_PX)),
            ui.make_persistent_id(("resize", name.as_str(), i)),
            Sense::drag(),
        );
        if r.dragged() {
            let d = state.drag.get_or_insert_with(|| Drag { band: name.clone(), index: i, resize: true, group: false, offset: Vec2::ZERO });
            d.offset = dragged_by(ui, d.offset + r.drag_delta());
        }
        if r.drag_stopped()
            && let Some(d) = state.drag.take()
        {
            let size = home.size() + d.offset;
            events.push(Event::Resize {
                band: name.clone(),
                index: i,
                width_mm: snap(f64::from(size.x / zoom)).max(SNAP_MM),
                height_mm: snap(f64::from(size.y / zoom)),
            });
        }
    }
}

/// How far the pointer has gone since the button was pressed (the drag's first pixels, before
/// egui calls it a drag, included), or `fallback` when the input doesn't say.
fn dragged_by(ui: &egui::Ui, fallback: Vec2) -> Vec2 {
    ui.input(|i| match (i.pointer.press_origin(), i.pointer.interact_pos()) {
        (Some(from), Some(to)) => to - from,
        _ => fallback,
    })
}

/// An element's box on the canvas.
/// Draws an embedded picture where the layout will put it; `false` when it can't be decoded.
fn picture_fits(
    painter: &egui::Painter,
    rect: Rect,
    el: &Element,
    data: &reportcraft_model::ImageData,
    (fit, anchor): (reportcraft_model::ImageFit, Option<reportcraft_model::ImageAnchor>),
    zoom: f32,
) -> bool {
    let Ok(p) = reportcraft_core::image::Picture::of(data) else { return false };
    let (dx, dy, w, h) = reportcraft_layout::fitted(fit, anchor, el.width_mm, el.height_mm, p.width_px, p.height_px);
    let at = Rect::from_min_size(rect.min + Vec2::new(dx as f32 * zoom, dy as f32 * zoom), Vec2::new(w as f32 * zoom, h as f32 * zoom));
    // A picture that covers its box overflows it on one side: the box cuts it, as the layout does.
    crate::pictures::paint(&painter.with_clip_rect(rect.intersect(painter.clip_rect())), at, data)
}

pub(crate) fn element_rect(band_top_left: Pos2, el: &Element, zoom: f32) -> Rect {
    Rect::from_min_size(
        band_top_left + Vec2::new(el.x_mm as f32 * zoom, el.y_mm as f32 * zoom),
        Vec2::new((el.width_mm as f32 * zoom).max(1.0), (el.height_mm as f32 * zoom).max(1.0)),
    )
}

fn draw_element(painter: &egui::Painter, el: &Element, rect: Rect, zoom: f32, selected: bool) {
    let outline = if selected { Stroke::new(2.0, Color32::from_rgb(0x1e, 0x6f, 0xd9)) } else { Stroke::new(1.0, Color32::from_gray(200)) };
    match &el.content {
        Content::Line { thickness_mm, color } => {
            let stroke = Stroke::new((*thickness_mm as f32 * zoom).max(1.0), colour(color));
            painter
                .line_segment([rect.left_top(), Pos2::new(rect.left() + el.width_mm as f32 * zoom, rect.top() + el.height_mm as f32 * zoom)], stroke);
        }
        Content::Rect { border_mm, border_color, fill } => {
            let fill = fill.as_deref().map_or(Color32::TRANSPARENT, colour);
            painter.rect(rect, CornerRadius::ZERO, fill, Stroke::new((*border_mm as f32 * zoom).max(1.0), colour(border_color)), StrokeKind::Middle);
        }
        Content::Image { data: Some(data), fit, anchor, .. } if picture_fits(painter, rect, el, data, (*fit, *anchor), zoom) => {}
        content => {
            let bg = el.style.background.map_or(Color32::from_rgb(0xf4, 0xf7, 0xfb), |c| Color32::from_rgb(c.0, c.1, c.2));
            painter.rect_filled(rect, CornerRadius::ZERO, bg);
            let text = label(content);
            let (at, align) = match el.style.align {
                reportcraft_model::Align::Left => (rect.left_center() + Vec2::new(2.0, 0.0), Align2::LEFT_CENTER),
                reportcraft_model::Align::Center => (rect.center(), Align2::CENTER_CENTER),
                reportcraft_model::Align::Right => (rect.right_center() - Vec2::new(2.0, 0.0), Align2::RIGHT_CENTER),
            };
            let size = (el.style.size_pt as f32 * 0.3528 * zoom).clamp(6.0, 48.0);
            let color = el.style.color.map_or(Color32::from_gray(40), |c| Color32::from_rgb(c.0, c.1, c.2));
            painter.with_clip_rect(rect).text(at, align, text, FontId::proportional(size), color);
        }
    }
    painter.rect_stroke(rect, CornerRadius::ZERO, outline, StrokeKind::Outside);
}
