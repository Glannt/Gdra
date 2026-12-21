use crate::ui::i18n::tr;
use eframe::egui::{self, pos2, Color32, Pos2, Rect, Sense, TextureHandle};
use std::path::PathBuf;
use crate::{models::conversion::OutputFormat, state::app_state::AppState, ui::{icons, theme, widgets}, utils::{format, os}};

/// Rendered preview of one image; produced off the UI thread by the app.
pub struct PreviewData {
    pub path: PathBuf,
    pub format: OutputFormat,
    pub original: TextureHandle,
    pub compressed: Option<TextureHandle>,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub original_size: (u32, u32),
    pub output_size: (u32, u32),
}

pub struct PreviewView { pub split: f32, pub compare: bool }
impl Default for PreviewView { fn default() -> Self { Self { split: 0.5, compare: true } } }

pub fn show(ui: &mut egui::Ui, state: &mut AppState, data: Option<&PreviewData>, loading: bool, error: Option<&str>,
            view: &mut PreviewView, min_height: f32) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(min_height);
        ui.horizontal(|ui| {
            widgets::icon(ui, icons::eye(), 18.0, theme::fg_muted());
            ui.label(theme::bold(tr("Preview", "Xem trước"), 15.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                widgets::toggle(ui, &mut view.compare).on_hover_text(tr("Compare", "So sánh"));
                // A narrow panel (or the longer vi heading) leaves no room: the label would be drawn over the heading.
                if ui.available_width() >= 60.0 { ui.label(theme::muted(tr("Compare", "So sánh"), 12.0)); }
                if loading { ui.spinner(); }
            });
        });
        ui.add_space(4.0);

        let area = egui::vec2(ui.available_width(), (min_height - 170.0).max(240.0));
        let (rect, resp) = ui.allocate_exact_size(area, Sense::click_and_drag());
        ui.painter().rect_filled(rect, 10, theme::bg());
        match data {
            Some(d) => image_area(ui, rect, &resp, d, view),
            None => placeholder(ui, rect, if loading { tr("Rendering preview…", "Đang tạo bản xem trước…") }
                else if state.selected_index.is_some() { tr("Preview unavailable", "Không xem trước được") }
                else { tr("Select an image in the queue to preview it", "Chọn một ảnh trong hàng chờ để xem trước") }),
        }
        if let Some(e) = error { ui.label(egui::RichText::new(e).size(11.0).color(theme::danger())); }

        ui.add_space(4.0);
        info_row(ui, state, data);
        ui.add_space(6.0);
        // Fixed-width buttons that wrap onto a second line when the panel is narrow.
        ui.horizontal_wrapped(|ui| {
            let size = egui::vec2(124.0, 30.0);
            let idle = !state.is_running;
            if widgets::secondary_button(ui, icons::download(), tr("Save this", "Lưu ảnh này"), size, idle && state.selected_index.is_some()).clicked() { state.start_selected(); }
            if widgets::primary_button(ui, icons::download(), tr("Save All", "Lưu tất cả"), size, idle && !state.files.is_empty()).clicked() { state.start(); }
            let folder = state.output_folder();
            if widgets::secondary_button(ui, icons::folder(), tr("Open folder", "Mở thư mục"), size, folder.is_some()).clicked() {
                if let Some(f) = folder { os::open(&f); }
            }
        });
    });
}

fn placeholder(ui: &egui::Ui, rect: Rect, text: &str) {
    let icon = Rect::from_center_size(rect.center() - egui::vec2(0.0, 18.0), egui::Vec2::splat(40.0));
    egui::Image::new(icons::image()).tint(theme::border()).paint_at(ui, icon);
    // Wrapped to the panel: a narrow panel otherwise lets the line run past both edges.
    let mut job = egui::text::LayoutJob::simple(text.into(), egui::FontId::proportional(13.0), theme::fg_muted(), (rect.width() - 24.0).max(40.0));
    job.halign = egui::Align::Center;
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(rect.center() + egui::vec2(0.0, 22.0 - galley.size().y / 2.0), galley, theme::fg_muted());
}

fn image_area(ui: &egui::Ui, rect: Rect, resp: &egui::Response, d: &PreviewData, view: &mut PreviewView) {
    let size = d.original.resolution_vec2();
    let img = Rect::from_center_size(rect.center(), size * (rect.width() / size.x).min(rect.height() / size.y));
    let full = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let painter = ui.painter_at(rect);
    let (pct, grew) = widgets::savings(d.input_bytes, d.output_bytes);
    // Badges sit on a dark overlay in both themes, so use the bright variants.
    let pct_color = if grew == theme::warning() { Color32::from_rgb(0xEB, 0xB2, 0x4B) } else { Color32::from_rgb(0x4A, 0xDE, 0x80) };

    match (&d.compressed, view.compare) {
        (Some(comp), true) => {
            if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.dragged() || resp.clicked()) {
                view.split = ((p.x - img.left()) / img.width()).clamp(0.0, 1.0);
            }
            if resp.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal); }
            let x = img.left() + img.width() * view.split;
            painter.image(d.original.id(), img, full, Color32::WHITE);
            painter.image(comp.id(), Rect::from_min_max(pos2(x, img.top()), img.max),
                Rect::from_min_max(pos2(view.split, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            painter.line_segment([pos2(x, img.top()), pos2(x, img.bottom())], egui::Stroke::new(2.0, Color32::WHITE));
            let knob = pos2(x, img.center().y);
            painter.circle(knob, 16.0, Color32::from_rgba_unmultiplied(20, 20, 22, 220), egui::Stroke::new(2.0, Color32::WHITE));
            egui::Image::new(icons::handle()).tint(Color32::WHITE).paint_at(ui, Rect::from_center_size(knob, egui::Vec2::splat(18.0)));
            badge(ui, &painter, img.left_top() + egui::vec2(10.0, 10.0), false, tr("Original", "Gốc"), &format::bytes(d.input_bytes), None);
        }
        (comp, _) => { painter.image(comp.as_ref().unwrap_or(&d.original).id(), img, full, Color32::WHITE); }
    }
    badge(ui, &painter, img.right_top() + egui::vec2(-10.0, 10.0), true, tr("Compressed", "Đã nén"), &format::bytes(d.output_bytes), Some((&pct, pct_color)));
}

/// Translucent label box drawn over the image.
fn badge(ui: &egui::Ui, painter: &egui::Painter, anchor: Pos2, right: bool, title: &str, value: &str, extra: Option<(&str, Color32)>) {
    let f = |t: &str, size: f32, c: Color32, bold: bool| ui.ctx().fonts_mut(|fo| fo.layout_no_wrap(t.to_owned(),
        if bold { theme::bold_font(size) } else { egui::FontId::proportional(size) }, c));
    let t = f(title, 11.0, Color32::from_gray(210), false);
    let v = f(value, 13.0, Color32::WHITE, true);
    let e = extra.map(|(s, c)| f(s, 12.0, c, true));
    let ew = e.as_ref().map_or(0.0, |g| g.size().x + 8.0);
    let w = t.size().x.max(v.size().x + ew) + 16.0;
    let h = t.size().y + v.size().y + 10.0;
    let min = if right { anchor - egui::vec2(w, 0.0) } else { anchor };
    let r = Rect::from_min_size(min, egui::vec2(w, h));
    painter.rect_filled(r, 6, Color32::from_rgba_unmultiplied(0, 0, 0, 160));
    let tp = r.min + egui::vec2(8.0, 5.0);
    let vp = tp + egui::vec2(0.0, t.size().y);
    painter.galley(tp, t, Color32::WHITE);
    let vw = v.size().x;
    painter.galley(vp, v, Color32::WHITE);
    if let Some(g) = e { painter.galley(vp + egui::vec2(vw + 8.0, 1.0), g, Color32::WHITE); }
}

fn info_row(ui: &mut egui::Ui, state: &AppState, data: Option<&PreviewData>) {
    let Some(file) = state.selected() else { return; };
    let data = data.filter(|d| d.path == file.path);
    let dims = |s: (u32, u32)| format!("{}×{}", s.0, s.1);
    ui.columns(2, |cols| {
        let ui = &mut cols[0];
        ui.horizontal(|ui| {
            ui.label(theme::bold(tr("Original:", "Gốc:"), 12.0));
            ui.add(egui::Label::new(egui::RichText::new(&file.name).size(12.0)).truncate());
        });
        let d = data.map(|d| dims(d.original_size)).unwrap_or_else(|| "—".into());
        ui.label(theme::muted(format!("{} · {} · {}", format::bytes(file.size_bytes), d, file.format), 11.0));

        let ui = &mut cols[1];
        let fmt = state.settings.format;
        let stem = file.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label(theme::bold(tr("Compressed:", "Đã nén:"), 12.0));
            ui.add(egui::Label::new(egui::RichText::new(format!("{stem}.{}", fmt.extension())).size(12.0)).truncate());
        });
        ui.horizontal(|ui| {
            match data {
                Some(d) => {
                    ui.label(theme::muted(format!("{} · {} · {}", format::bytes(d.output_bytes), dims(d.output_size), d.format.label().to_uppercase()), 11.0));
                    let (pct, c) = widgets::savings(d.input_bytes, d.output_bytes);
                    widgets::pill(ui, &pct, c, theme::accent_soft());
                }
                None => { ui.label(theme::muted("—", 11.0)); }
            }
        });
    });
}
