use crate::ui::i18n::tr;
use eframe::egui::{self, Sense, Stroke};
use crate::{models::image_file::SUPPORTED_EXTENSIONS, state::app_state::AppState, ui::{icons, theme, widgets}};

/// Click to browse files; files and folders dropped anywhere on the window are added by the app.
pub fn show(ui: &mut egui::Ui, state: &mut AppState, dragging: bool, height: f32) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let hot = dragging || resp.hovered();
    ui.painter().rect_filled(rect, 14, if hot { theme::accent_soft() } else { theme::surface() });
    widgets::dashed_rect(ui.painter(), rect.shrink(1.0), Stroke::new(1.5, if hot { theme::accent() } else { theme::border() }));
    if resp.clicked() {
        if let Some(paths) = rfd::FileDialog::new().add_filter(tr("Images", "Ảnh"), SUPPORTED_EXTENSIONS).pick_files() { state.add_paths(paths); }
    }

    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(16.0)).layout(egui::Layout::top_down(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.add_space((height - 170.0).max(0.0) / 2.0);
        widgets::icon(ui, icons::upload(), 36.0, theme::accent_text());
        ui.add_space(6.0);
        ui.label(theme::bold(if dragging { tr("Release to add", "Thả để thêm") } else { tr("Drop your images or folders here", "Thả ảnh hoặc thư mục vào đây") }, 17.0));
        ui.label(theme::muted(tr("or click to browse files", "hoặc bấm để chọn file"), 13.0));
        ui.add_space(8.0);
        if widgets::secondary_button(ui, icons::folder(), tr("Choose folder", "Chọn thư mục"), egui::vec2(150.0, 32.0), true).clicked() {
            if let Some(folder) = rfd::FileDialog::new().pick_folder() { state.add_paths([folder]); }
        }
        ui.add_space(6.0);
        ui.label(theme::muted(tr("JPG, PNG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA, QOI  ·  Folders are scanned automatically", "JPG, PNG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA, QOI  ·  Tự quét thư mục"), 11.0));
    });
}
