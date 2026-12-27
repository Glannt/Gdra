//! The window draws its own title bar (no native caption): a drag strip across the top, the window buttons on the
//! right, and resize handles on the edges. Sizes are in points, so every DPI scale works the same.
use crate::ui::theme;
use eframe::egui::{self, Color32, CursorIcon, Rect, ResizeDirection, Sense, Stroke, ViewportCommand};

pub const HEIGHT: f32 = 34.0;
const BUTTON_W: f32 = 46.0;
const EDGE: f32 = 5.0;

/// Drag strip and window buttons over `full` (the whole window). Call after the content so it gets the input.
pub fn show(ui: &mut egui::Ui, full: Rect) {
    let ctx = ui.ctx().clone();
    let maximized = ctx.input(|i| i.viewport().maximized).unwrap_or(false);
    let strip = Rect::from_min_size(full.min, egui::vec2(full.width() - 3.0 * BUTTON_W, HEIGHT));
    let drag = ui.interact(strip, egui::Id::unique("gdra-title-drag"), Sense::click_and_drag());
    if drag.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started_by(egui::PointerButton::Primary) {
        // Windows moves the window itself (and restores a maximized one when dragged, like a native caption).
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }

    let mut x = full.right() - 3.0 * BUTTON_W;
    for kind in [Kind::Minimize, Kind::Maximize, Kind::Close] {
        let rect = Rect::from_min_size(egui::pos2(x, full.top()), egui::vec2(BUTTON_W, HEIGHT));
        x += BUTTON_W;
        let resp = ui.interact(rect, egui::Id::unique(("gdra-title-button", kind as u8)), Sense::click());
        let snap = kind == Kind::Maximize && crate::platform::MAX_HOVER.load(std::sync::atomic::Ordering::Relaxed);
        if kind == Kind::Maximize {
            // Windows answers mouse input over this rect itself (Snap Layouts), so it needs it in client pixels.
            let px = rect * ctx.pixels_per_point();
            for (slot, v) in crate::platform::MAX_BUTTON.iter().zip([px.left(), px.top(), px.right(), px.bottom()]) { slot.store(v.round() as i32, std::sync::atomic::Ordering::Relaxed); }
        }
        let hover = ctx.animate_bool_with_time(resp.id, resp.hovered() || snap, 0.1);
        let (fill, ink) = match kind {
            Kind::Close => (Color32::from_rgb(196, 43, 28), if hover > 0.5 { Color32::WHITE } else { theme::fg() }),
            _ => (theme::hover(), theme::fg()),
        };
        if hover > 0.0 { ui.painter().rect_filled(rect, 0, fill.gamma_multiply(hover)); }
        paint_glyph(ui.painter(), rect.center(), kind, maximized, ink);
        if resp.clicked() {
            ctx.send_viewport_cmd(match kind {
                Kind::Minimize => ViewportCommand::Minimized(true),
                Kind::Maximize => ViewportCommand::Maximized(!maximized),
                Kind::Close => ViewportCommand::Close,
            });
        }
    }
    if !maximized { resize_handles(ui, full); }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind { Minimize, Maximize, Close }

/// Segoe-style 10-point glyphs drawn as lines, crisp at any scale.
fn paint_glyph(p: &egui::Painter, c: egui::Pos2, kind: Kind, maximized: bool, ink: Color32) {
    let s = Stroke::new(1.0, ink);
    let h = 5.0;
    match kind {
        Kind::Minimize => { p.hline(c.x - h..=c.x + h, c.y, s); }
        Kind::Maximize if maximized => {
            // Restore: two overlapping squares.
            p.rect_stroke(Rect::from_min_size(egui::pos2(c.x - h, c.y - h + 2.0), egui::vec2(8.0, 8.0)), 1.0, s, egui::StrokeKind::Middle);
            p.line_segment([egui::pos2(c.x - h + 2.0, c.y - h), egui::pos2(c.x + h, c.y - h)], s);
            p.line_segment([egui::pos2(c.x + h, c.y - h), egui::pos2(c.x + h, c.y + h - 2.0)], s);
        }
        Kind::Maximize => { p.rect_stroke(Rect::from_center_size(c, egui::Vec2::splat(2.0 * h)), 1.0, s, egui::StrokeKind::Middle); }
        Kind::Close => {
            p.line_segment([c + egui::vec2(-h, -h), c + egui::vec2(h, h)], s);
            p.line_segment([c + egui::vec2(h, -h), c + egui::vec2(-h, h)], s);
        }
    }
}

/// Invisible 5-point bands on the edges (corners first) that hand the resize to Windows.
fn resize_handles(ui: &mut egui::Ui, full: Rect) {
    use ResizeDirection::*;
    let (l, r, t, b) = (full.left(), full.right(), full.top(), full.bottom());
    let c = 2.0 * EDGE;
    let zones = [
        (Rect::from_min_max(egui::pos2(l, t), egui::pos2(l + c, t + c)), NorthWest, CursorIcon::ResizeNwSe),
        (Rect::from_min_max(egui::pos2(r - c, t), egui::pos2(r, t + c)), NorthEast, CursorIcon::ResizeNeSw),
        (Rect::from_min_max(egui::pos2(l, b - c), egui::pos2(l + c, b)), SouthWest, CursorIcon::ResizeNeSw),
        (Rect::from_min_max(egui::pos2(r - c, b - c), egui::pos2(r, b)), SouthEast, CursorIcon::ResizeNwSe),
        (Rect::from_min_max(egui::pos2(l, t), egui::pos2(r, t + EDGE)), North, CursorIcon::ResizeVertical),
        (Rect::from_min_max(egui::pos2(l, b - EDGE), egui::pos2(r, b)), South, CursorIcon::ResizeVertical),
        (Rect::from_min_max(egui::pos2(l, t), egui::pos2(l + EDGE, b)), West, CursorIcon::ResizeHorizontal),
        (Rect::from_min_max(egui::pos2(r - EDGE, t), egui::pos2(r, b)), East, CursorIcon::ResizeHorizontal),
    ];
    // Interact in reverse so the corners (first in the list) end up on top.
    for (i, (rect, dir, cursor)) in zones.into_iter().enumerate().rev() {
        let resp = ui.interact(rect, egui::Id::unique(("gdra-resize", i)), Sense::drag()).on_hover_cursor(cursor);
        if resp.drag_started_by(egui::PointerButton::Primary) { ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(dir)); }
    }
}
