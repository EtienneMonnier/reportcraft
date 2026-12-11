//! The arrow keys move the selected element on the canvas: one grid step (0.5 mm) per press,
//! 5 mm with Shift. Each press is one `report.setElement`, an undo step named "Move element".

use serde_json::json;

use crate::Designer;
use crate::canvas::{SNAP_MM, snap};

/// How far Shift+arrow moves the selected element (mm).
pub(crate) const BIG_STEP_MM: f64 = 5.0;

/// How far an arrow key moves an element (mm, right and down positive); `None` for another key,
/// or an arrow held with Ctrl, Alt or the command key (left to the rest of the window).
pub(crate) fn step(key: egui::Key, modifiers: egui::Modifiers) -> Option<(f64, f64)> {
    if modifiers.ctrl || modifiers.alt || modifiers.command || modifiers.mac_cmd {
        return None;
    }
    let d = if modifiers.shift { BIG_STEP_MM } else { SNAP_MM };
    match key {
        egui::Key::ArrowLeft => Some((-d, 0.0)),
        egui::Key::ArrowRight => Some((d, 0.0)),
        egui::Key::ArrowUp => Some((0.0, -d)),
        egui::Key::ArrowDown => Some((0.0, d)),
        _ => None,
    }
}

impl Designer {
    /// Moves the selected element by `dx`, `dy` millimetres, on the grid and never past the
    /// band's top or left edge; nothing when no element is selected or it can't move further.
    pub fn nudge_selected(&mut self, dx: f64, dy: f64) {
        if self.selection().len() > 1 {
            self.move_selection(dx, dy, "Move elements");
            return;
        }
        let Some((band, index)) = self.selected.clone() else { return };
        let Some(mut el) = self.element(&band, index) else { return };
        let (x, y) = (snap(el.x_mm + dx), snap(el.y_mm + dy));
        if (x - el.x_mm).abs() < 1e-9 && (y - el.y_mm).abs() < 1e-9 {
            return;
        }
        el.x_mm = x;
        el.y_mm = y;
        self.run_as("report.setElement", json!({"band": band, "index": index, "element": el}), Some("Move element"));
    }

    /// The arrow keys pressed this frame, held keys repeating included.
    pub(crate) fn nudge_keys(&mut self, ui: &egui::Ui) {
        let steps: Vec<(f64, f64)> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, .. } => step(*key, *modifiers),
                    _ => None,
                })
                .collect()
        });
        for (dx, dy) in steps {
            self.nudge_selected(dx, dy);
        }
    }
}
