use crate::ui::i18n::tr;
use eframe::egui::{self, Color32, RichText, Sense};
use crate::{security::Verdict, models::image_file::FileStatus, state::app_state::AppState, ui::{icons, theme, widgets}, utils::format};

const ROW_H: f32 = 36.0;

pub enum Action { None, Details(usize) }

/// Virtualised list: only visible rows are laid out, names are truncated; full info lives in the details modal.
pub fn show(ui: &mut egui::Ui, state: &mut AppState) -> Action {
    let mut action = Action::None;
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            widgets::icon(ui, icons::layers(), 18.0, theme::fg_muted());
            ui.label(theme::bold(tr("Queue", "Hàng chờ"), 15.0));
            ui.label(theme::muted(format!("{} {} · {}", state.files.len(), tr("image(s)", "ảnh"), format::bytes(state.total_input_bytes())), 12.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !state.files.is_empty() && widgets::secondary_button(ui, icons::trash(), tr("Clear all", "Xoá hết"), egui::vec2(110.0, 30.0), !state.is_running).clicked() {
                    state.clear();
                }
            });
        });
        if state.files.is_empty() {
            ui.add_space(14.0);
            ui.vertical_centered(|ui| ui.label(theme::muted(tr("No images yet — drop files or folders anywhere in the window.", "Chưa có ảnh — thả file hoặc thư mục vào bất kỳ đâu trong cửa sổ."), 12.0)));
            ui.add_space(14.0);
            return;
        }
        let cols = columns(ui.available_width());
        header(ui, &cols);
        let mut remove = None;
        let visible = state.files.len().min(8) as f32 * ROW_H;
        egui::ScrollArea::vertical().min_scrolled_height(visible).max_height(visible).auto_shrink([false, true])
            .show_rows(ui, ROW_H, state.files.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for i in range {
                    match row(ui, state, i, &cols) {
                        RowAction::Select => state.selected_index = Some(i),
                        RowAction::Details => action = Action::Details(i),
                        RowAction::Remove => remove = Some(i),
                        RowAction::None => {}
                    }
                }
            });
        if let Some(i) = remove { state.remove_file(i); }
    });
    action
}

enum RowAction { None, Select, Details, Remove }

const LEAD: f32 = 34.0; // padding + file icon
const ACTIONS: f32 = 80.0; // info + remove buttons, room for the scrollbar

/// Widths of: name, format, size, output, status.
fn columns(total: f32) -> [f32; 5] {
    let fixed = [70.0, 90.0, 120.0, 100.0];
    let name = (total - LEAD - ACTIONS - fixed.iter().sum::<f32>()).max(120.0);
    [name, fixed[0], fixed[1], fixed[2], fixed[3]]
}

fn header(ui: &mut egui::Ui, cols: &[f32; 5]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(LEAD);
        for (t, w) in [tr("NAME", "TÊN"), tr("FORMAT", "ĐỊNH DẠNG"), tr("SIZE", "DUNG LƯỢNG"), tr("OUTPUT", "ĐẦU RA"), tr("STATUS", "TRẠNG THÁI")].iter().zip(cols) {
            cell(ui, *w, 20.0, theme::muted(*t, 10.0));
        }
    });
}

fn row(ui: &mut egui::Ui, state: &AppState, i: usize, cols: &[f32; 5]) -> RowAction {
    let f = &state.files[i];
    let rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), ROW_H - 2.0));
    // Interact with the row first so the buttons added on top keep their own clicks.
    let resp = ui.interact(rect, ui.scope_id().with(("row", i)), Sense::click());
    let selected = state.selected_index == Some(i);
    let fill = if selected { theme::accent_soft() } else if resp.hovered() { theme::surface_alt() } else { Color32::TRANSPARENT };
    ui.painter().rect_filled(rect, 8, fill);
    if selected { ui.painter().rect_stroke(rect, 8, egui::Stroke::new(1.0, theme::accent()), egui::StrokeKind::Inside); }

    let mut out = if resp.double_clicked() { RowAction::Details } else if resp.clicked() { RowAction::Select } else { RowAction::None };
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(8.0);
        match f.scan.as_ref().map(|s| s.verdict) {
            Some(v) if v > Verdict::Clean => { widgets::icon(ui, icons::shield(), 16.0, theme::warning()).on_hover_text(tr("Suspicious: see details", "Đáng ngờ: xem chi tiết")); }
            _ => { widgets::icon(ui, icons::image(), 16.0, if selected { theme::accent_text() } else { theme::fg_muted() }); }
        }
        ui.add_space(LEAD - 24.0);
        let h = rect.height();
        cell(ui, cols[0], h, RichText::new(&f.name).size(13.0));
        cell(ui, cols[1], h, RichText::new(&f.format).size(12.0).color(theme::fg_muted()));
        cell(ui, cols[2], h, RichText::new(format::bytes(f.size_bytes)).size(12.0).color(theme::fg_muted()));
        let output = f.output_size.map(|o| format!("{} ({})", format::bytes(o), widgets::savings(f.size_bytes, o).0)).unwrap_or_else(|| "—".into());
        cell(ui, cols[3], h, RichText::new(output).size(12.0).color(if f.output_size.is_some() { theme::accent_text() } else { theme::fg_muted() }));
        let (label, color) = status(&f.status);
        cell(ui, cols[4], h, RichText::new(label).size(12.0).color(color));
        ui.spacing_mut().item_spacing.x = 6.0;
        if widgets::ghost_icon(ui, icons::info(), tr("Details", "Chi tiết")).clicked() { out = RowAction::Details; }
        if widgets::ghost_icon(ui, icons::close(), tr("Remove", "Gỡ")).clicked() { out = RowAction::Remove; }
    });
    ui.add_space(2.0);
    out
}

/// Left-aligned, single-line cell; long text ends in "…".
fn cell(ui: &mut egui::Ui, w: f32, h: f32, text: RichText) {
    ui.allocate_ui_with_layout(egui::vec2(w - 8.0, h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_width(w - 8.0);
        ui.add(egui::Label::new(text).truncate().selectable(false));
    });
    ui.add_space(8.0);
}

pub fn status(s: &FileStatus) -> (&'static str, Color32) {
    match s {
        FileStatus::Queued => (tr("Queued", "Đang chờ"), theme::fg_muted()),
        FileStatus::Processing => (tr("Processing", "Đang xử lý"), theme::warning()),
        FileStatus::Completed => (tr("Done", "Xong"), theme::accent_text()),
        FileStatus::Failed(_) => (tr("Failed", "Lỗi"), theme::danger()),
        FileStatus::Skipped(_) => (tr("Skipped", "Bỏ qua"), theme::warning()),
    }
}
