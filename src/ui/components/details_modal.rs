use crate::ui::i18n::{pick, tr};
use eframe::egui::{self, RichText};
use crate::{engine::decoder, security::Verdict, models::image_file::FileStatus, state::app_state::AppState, ui::{components::file_table, icons, theme, widgets}, utils::{format, os}};

/// Full information about one queued image. Dimensions are read lazily (header only) the first time it opens.
/// Returns false when the modal should close.
pub fn show(ctx: &egui::Context, state: &mut AppState, index: usize) -> bool {
    let Some(file) = state.files.get_mut(index) else { return false; };
    if file.width.is_none() {
        // Header read only; on error store 0×0 so it is not retried every frame.
        let (w, h) = decoder::dimensions(&file.path).unwrap_or((0, 0));
        (file.width, file.height) = (Some(w), Some(h));
    }
    let file = file.clone();
    let mut keep = true;
    let frame = egui::Frame::new().fill(theme::surface()).stroke(egui::Stroke::new(1.0, theme::border())).corner_radius(14).inner_margin(20);
    let resp = egui::Modal::new(egui::Id::unique("image-details")).frame(frame).show(ctx, |ui| {
        ui.set_width(540.0);
        ui.horizontal(|ui| {
            widgets::icon_tile(ui, icons::image(), theme::accent_text(), theme::accent_soft());
            ui.label(theme::bold(tr("Image details", "Chi tiết ảnh"), 17.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::ghost_icon(ui, icons::close(), tr("Close", "Đóng")).clicked() { keep = false; }
            });
        });
        ui.separator();
        let location = file.path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        let dims = match (file.width, file.height) { (Some(w), Some(h)) if w > 0 => format!("{w} × {h} px"), _ => tr("Unreadable", "Không đọc được").into() };
        let (status, color) = file_table::status(&file.status);
        egui::Grid::new("details-grid").num_columns(2).spacing([16.0, 8.0]).min_col_width(90.0).show(ui, |ui| {
            let field = |ui: &mut egui::Ui, k: &str, v: RichText| {
                ui.label(theme::muted(k, 12.0));
                ui.add(egui::Label::new(v).wrap());
                ui.end_row();
            };
            field(ui, tr("File name", "Tên file"), RichText::new(&file.name).size(13.0));
            field(ui, tr("Location", "Vị trí"), RichText::new(&location).size(12.0));
            field(ui, tr("Format", "Định dạng"), RichText::new(&file.format).size(13.0));
            field(ui, tr("File size", "Dung lượng"), RichText::new(format!("{} ({} {})", format::bytes(file.size_bytes), file.size_bytes, tr("bytes", "byte"))).size(13.0));
            field(ui, tr("Dimensions", "Kích thước"), RichText::new(dims).size(13.0));
            field(ui, tr("Status", "Trạng thái"), RichText::new(status).size(13.0).color(color));
            if let FileStatus::Failed(e) | FileStatus::Skipped(e) = &file.status { field(ui, tr("Reason", "Lý do"), RichText::new(e).size(12.0).color(theme::danger())); }
            if let Some(s) = &file.scan {
                let (label, color) = match s.verdict { Verdict::Clean => (tr("Clean", "Sạch"), theme::accent_text()), Verdict::Suspicious => (tr("Suspicious", "Đáng ngờ"), theme::warning()), Verdict::Malicious => (tr("Malicious", "Độc hại"), theme::danger()) };
                field(ui, tr("Security", "Bảo mật"), RichText::new(format!("{label} ({} {})", s.score, tr("points", "điểm"))).size(13.0).color(color));
                for x in s.findings.iter() { field(ui, "", RichText::new(format!("{}  —  {}", pick(x.en, x.vi), x.detail)).size(11.0).color(theme::fg_muted())); }
            }
            if let Some(p) = &file.output_path { field(ui, tr("Output file", "File đầu ra"), RichText::new(p.display().to_string()).size(12.0)); }
            if let Some(o) = file.output_size {
                field(ui, tr("Output size", "Dung lượng đầu ra"), RichText::new(format!("{}  ({})", format::bytes(o), widgets::savings(file.size_bytes, o).0)).size(13.0).color(theme::accent_text()));
            }
        });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let size = egui::vec2(160.0, 36.0);
            if widgets::secondary_button(ui, icons::folder(), tr("Show in folder", "Mở thư mục"), size, true).clicked() { os::reveal(&file.path); }
            if let Some(p) = &file.output_path {
                if widgets::secondary_button(ui, icons::download(), tr("Show output", "Mở file đầu ra"), size, true).clicked() { os::reveal(p); }
            }
            if widgets::primary_button(ui, icons::eye(), tr("Preview", "Xem trước"), size, true).clicked() { state.selected_index = Some(index); keep = false; }
        });
    });
    keep && !resp.should_close()
}
