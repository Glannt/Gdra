use eframe::egui::{self, Color32, ImageSource, Response, RichText, Sense, Stroke, Ui, Vec2};
use super::theme;

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    // Flat panel: a slightly lighter fill, no border, so pages stay light.
    egui::Frame::new().fill(theme::card_bg()).corner_radius(10).inner_margin(14).show(ui, add).inner
}

pub fn icon(ui: &mut Ui, src: ImageSource<'static>, size: f32, color: Color32) -> Response {
    ui.add(egui::Image::new(src).fit_to_exact_size(Vec2::splat(size)).tint(color))
}

/// Icon centred in a small rounded tile (sidebar items, feature badges).
pub fn icon_tile(ui: &mut Ui, src: ImageSource<'static>, color: Color32, fill: Color32) {
    egui::Frame::new().fill(fill).corner_radius(8).inner_margin(7).show(ui, |ui| { icon(ui, src, 18.0, color); });
}

fn icon_button(src: ImageSource<'static>, text: &str, fg: Color32) -> egui::Button<'static> {
    egui::Button::image_and_text(egui::Image::new(src).fit_to_exact_size(Vec2::splat(14.0)).tint(fg),
        RichText::new(text.to_owned()).size(13.0).color(fg))
}

pub fn primary_button(ui: &mut Ui, src: ImageSource<'static>, text: &str, size: Vec2, enabled: bool) -> Response {
    let size = compact(size);
    let b = icon_button(src, text, Color32::WHITE).corner_radius(7).min_size(size);
    sized(ui, size, enabled, b, Fills { rest: theme::accent(), hover: theme::accent_active(), stroke: Stroke::NONE })
}

pub fn secondary_button(ui: &mut Ui, src: ImageSource<'static>, text: &str, size: Vec2, enabled: bool) -> Response {
    let size = compact(size);
    let b = icon_button(src, text, theme::fg()).corner_radius(7).min_size(size);
    sized(ui, size, enabled, b, Fills { rest: theme::surface_alt(), hover: theme::hover(), stroke: Stroke::new(1.0, theme::border()) })
}

/// Small square icon-only button.
pub fn ghost_icon(ui: &mut Ui, src: ImageSource<'static>, tip: &str) -> Response {
    let b = egui::Button::image(egui::Image::new(src).fit_to_exact_size(Vec2::splat(14.0)).tint(theme::fg_muted()))
        .corner_radius(6).min_size(Vec2::splat(26.0));
    with_fills(ui, Fills { rest: Color32::TRANSPARENT, hover: theme::hover(), stroke: Stroke::NONE }, |ui| ui.add(b)).on_hover_text(tip)
}

/// Option chip: selected = dark green fill with green border.
pub fn chip(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let (fill, stroke, color) = if selected { (theme::accent_soft(), theme::accent(), theme::accent_text()) }
        else { (theme::surface_alt(), theme::border(), theme::fg()) };
    let hover = if selected { fill } else { theme::hover() };
    let b = egui::Button::new(theme::bold(text, 12.5).color(color)).corner_radius(6).min_size(egui::vec2(56.0, 28.0));
    with_fills(ui, Fills { rest: fill, hover, stroke: Stroke::new(1.0, stroke) }, |ui| ui.add(b))
}

/// iOS-style switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(38.0, 21.0), Sense::click());
    if resp.clicked() { *on = !*on; resp.mark_changed(); }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let r = rect.height() / 2.0;
    let fill = if *on { theme::accent() } else { theme::border() };
    ui.painter().rect(rect, r, fill, Stroke::new(1.0, theme::border()), egui::StrokeKind::Inside);
    let x = egui::lerp((rect.left() + r)..=(rect.right() - r), t);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), r - 3.5, Color32::WHITE);
    resp
}

/// Rounded pill with text, e.g. "-87%".
pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new().fill(bg).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| ui.label(theme::bold(text, 11.0).color(fg)));
}

/// "-87%" style reduction, or "+12%" when the output grew.
pub fn savings(input: u64, output: u64) -> (String, Color32) {
    if input == 0 { return ("—".into(), theme::fg_muted()); }
    let pct = (output as f64 / input as f64 - 1.0) * 100.0;
    if pct <= 0.0 { (format!("{:.0}%", pct), theme::accent_text()) } else { (format!("+{:.0}%", pct), theme::warning()) }
}

/// Dashed rectangle outline.
pub fn dashed_rect(painter: &egui::Painter, rect: egui::Rect, stroke: Stroke) {
    let pts = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    painter.extend(egui::Shape::dashed_line(&pts, stroke, 7.0, 5.0));
}

#[cfg(test)]
mod tests {
    #[test]
    fn savings_sign() {
        assert_eq!(super::savings(1000, 130).0, "-87%");
        assert_eq!(super::savings(100, 112).0, "+12%");
        assert_eq!(super::savings(0, 5).0, "—");
    }
}

/// Button filling exactly `size` with its content centred.
/// Compact desktop UI: no button taller than 30 px, whatever the caller asked for.
fn compact(size: Vec2) -> Vec2 { egui::vec2(size.x, size.y.min(30.0)) }

struct Fills { rest: Color32, hover: Color32, stroke: Stroke }

/// Adds a button whose background is `rest`, and `hover` while hovered or pressed. Size and border never change.
fn with_fills<R>(ui: &mut Ui, f: Fills, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for (s, fill) in [(&mut w.inactive, f.rest), (&mut w.hovered, f.hover), (&mut w.active, f.hover)] {
            s.weak_bg_fill = fill;
            s.bg_fill = fill;
            s.bg_stroke = f.stroke;
            s.expansion = 0.0;
        }
        add(ui)
    }).inner
}

fn sized(ui: &mut Ui, size: Vec2, enabled: bool, b: egui::Button<'_>, f: Fills) -> Response {
    ui.allocate_ui_with_layout(size, egui::Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| with_fills(ui, f, |ui| ui.add_enabled(enabled, b))).inner
}

/// Text tabs with an accent underline under the current one, on a 1 px baseline (Settings).
pub fn underline_tabs(ui: &mut Ui, labels: &[&str], current: &mut usize) {
    let (base_y, left, right) = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 18.0;
        let mut bottom = ui.min_rect().bottom();
        for (i, label) in labels.iter().enumerate() {
            let galley = ui.painter().layout_no_wrap(label.to_string(), theme::bold_font(13.0), Color32::PLACEHOLDER);
            let (rect, resp) = ui.allocate_exact_size(galley.size() + egui::vec2(0.0, 12.0), Sense::click());
            let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() { *current = i; }
            let on = *current == i;
            let ink = if on { theme::accent_text() } else if resp.hovered() { theme::fg() } else { theme::fg_muted() };
            ui.painter().galley(rect.left_top(), galley, ink);
            let t = ui.ctx().animate_bool_with_time(resp.id, on, 0.15);
            if t > 0.0 {
                let w = rect.width() * t;
                let bar = egui::Rect::from_min_size(egui::pos2(rect.center().x - w / 2.0, rect.bottom() - 2.0), egui::vec2(w, 2.0));
                ui.painter().rect_filled(bar, 1.0, theme::accent());
            }
            bottom = bottom.max(rect.bottom());
        }
        (bottom, ui.min_rect().left(), ui.max_rect().right())
    }).inner;
    ui.painter().hline(left..=right, base_y + 0.5, Stroke::new(1.0, theme::border()));
}

/// Chip with an icon before the text (theme choice).
pub fn icon_chip(ui: &mut Ui, src: ImageSource<'static>, text: &str, selected: bool) -> Response {
    let (fill, stroke, color) = if selected { (theme::accent_soft(), theme::accent(), theme::accent_text()) }
        else { (theme::surface_alt(), theme::border(), theme::fg()) };
    let hover = if selected { fill } else { theme::hover() };
    let b = egui::Button::image_and_text(egui::Image::new(src).fit_to_exact_size(Vec2::splat(14.0)).tint(color), theme::bold(text, 12.5).color(color))
        .corner_radius(6).min_size(egui::vec2(56.0, 28.0));
    with_fills(ui, Fills { rest: fill, hover, stroke: Stroke::new(1.0, stroke) }, |ui| ui.add(b))
}

/// Where a child window (File info, editor) opens: 48 points inside the main window, so on its monitor and scale.
/// Without a position Windows picks one (CW_USEDEFAULT), possibly on another monitor with another scale; egui then
/// sizes the window with the main window's scale and it can open at the wrong size (retest N-1).
pub fn child_pos(root: &egui::Context) -> egui::Pos2 {
    let main = root.input(|i| i.viewport().outer_rect).map(|r| r.min + Vec2::splat(48.0));
    // Not known yet, or minimized (about -32000): the primary monitor instead.
    main.filter(|p| p.x > -10_000.0 && p.y > -10_000.0).unwrap_or_else(|| {
        crate::utils::os::work_area(root.pixels_per_point()).map_or(egui::pos2(48.0, 48.0), |a| a.min + Vec2::splat(48.0))
    })
}
