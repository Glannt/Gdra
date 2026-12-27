//! First-run guide (SPEC S16): how to open the wheel. Also opened from tray "How to use".
use crate::ui::{i18n::tr, icons, theme, wheel::hotkey_label, widgets};
use eframe::egui;

/// Returns true when the user closes it.
pub fn show(ctx: &egui::Context, hotkey: (u32, u32)) -> bool {
    let mut done = false;
    let key = hotkey_label(hotkey);
    let modal = egui::Modal::new(egui::Id::unique("gdra-guide")).frame(egui::Frame::new().fill(theme::surface()).corner_radius(14).inner_margin(24)
        .stroke(egui::Stroke::new(1.0, theme::border())));
    let resp = modal.show(ctx, |ui| {
        ui.set_width(460.0);
        ui.label(theme::bold(tr("Gdra works from Explorer", "Gdra làm việc ngay trong Explorer"), 20.0));
        ui.add_space(4.0);
        ui.label(theme::muted(tr("It stays in the tray. Originals are never changed.", "App chạy ở khay. File gốc không bao giờ bị sửa."), 13.0));
        ui.add_space(14.0);
        let steps = [
            (tr("Drag a file and tap Shift", "Kéo file rồi bấm Shift"),
             tr("Start dragging in Explorer or on the desktop, keep the button down, tap Shift: the wheel opens at the pointer.",
                "Bắt đầu kéo trong Explorer hoặc Desktop, giữ chuột, bấm Shift: vòng thao tác hiện tại con trỏ.")),
            (tr("Tap Shift again to switch", "Bấm Shift lần nữa để đổi"),
             tr("Convert → Tools → Actions. Hold over a group for a moment to open it; release on an item to run it.",
                "Convert → Tools → Actions. Giữ chuột trên một nhóm để mở nhóm; thả lên một mục để chạy.")),
            (tr("Or select files and press the shortcut", "Hoặc chọn file rồi bấm phím tắt"), ""),
            (tr("Undo from the notice", "Hoàn tác từ thông báo"),
             tr("Each result shows a notice with Undo for a few seconds; Jobs keeps the history.",
                "Mỗi kết quả có thông báo kèm Hoàn tác trong vài giây; trang Tác vụ giữ lịch sử.")),
        ];
        for (i, (title, body)) in steps.into_iter().enumerate() {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 13.0, theme::accent());
                ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, (i + 1).to_string(), theme::bold_font(13.0), theme::on_accent());
                ui.vertical(|ui| {
                    ui.label(theme::bold(title, 14.0));
                    let body = if body.is_empty() { format!("{key} — {}", tr("opens the wheel for the files selected in Explorer.", "mở vòng cho các file đang chọn trong Explorer.")) } else { body.to_string() };
                    ui.add(egui::Label::new(theme::muted(body.as_str(), 12.5)).wrap());
                });
            });
            ui.add_space(10.0);
        }
        ui.add_space(6.0);
        if widgets::primary_button(ui, icons::zap(), tr("Got it", "Đã hiểu"), egui::vec2(140.0, 36.0), true).clicked() { done = true; }
    });
    done || resp.should_close()
}
