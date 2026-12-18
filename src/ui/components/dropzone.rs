use crate::ui::i18n::tr;
use eframe::egui::{self, Sense, Stroke};
use crate::{models::image_file::SUPPORTED_EXTENSIONS, state::app_state::AppState, ui::{icons, theme, widgets}};

/// Click to browse files; files and folders dropped anywhere on the window are added by the app.
pub fn show(ui: &mut egui::Ui, state: &mut AppState, dragging: bool, height: f32) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hot = dragging || resp.hovered();
    ui.painter().rect_filled(rect, 10, if hot { theme::accent_soft() } else { theme::card_bg() });
    widgets::dashed_rect(ui.painter(), rect.shrink(1.0), Stroke::new(1.5, if hot { theme::accent() } else { theme::border() }));
    if resp.clicked() {
        if let Some(paths) = rfd::FileDialog::new().add_filter(tr("Images", "Ảnh"), SUPPORTED_EXTENSIONS).pick_files() { state.add_paths(paths); }
    }

    // One compact row: icon, what to do, formats, and the folder button on the right.
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(18.0, 8.0))).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        widgets::icon(ui, icons::upload(), 26.0, theme::accent_text());
        ui.add_space(6.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(theme::bold(if dragging { tr("Release to add", "Thả để thêm") } else { tr("Drop images or folders here, or click to browse", "Thả ảnh hoặc thư mục vào đây, hoặc bấm để chọn") }, 14.0));
            ui.label(theme::muted(tr("JPG, PNG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA, QOI, SVG  ·  Folders are scanned automatically", "JPG, PNG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA, QOI, SVG  ·  Tự quét thư mục"), 11.0));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::secondary_button(ui, icons::folder(), tr("Choose folder", "Chọn thư mục"), egui::vec2(140.0, 28.0), true).clicked() {
                if let Some(folder) = rfd::FileDialog::new().pick_folder() { state.add_paths([folder]); }
            }
        });
    });
}
