use eframe::egui;
use crate::{state::app_state::AppState, ui::{components::{dropzone, file_table, preview_panel::{self, PreviewData, PreviewView}, settings_panel, status_bar}}};

pub struct PageArgs<'a> {
    pub preview: Option<&'a PreviewData>,
    pub preview_loading: bool,
    pub preview_error: Option<&'a str>,
    pub view: &'a mut PreviewView,
    pub dragging: bool,
}

pub fn show(ui: &mut egui::Ui, state: &mut AppState, args: PageArgs) -> file_table::Action {
    let width = ui.available_width();
    let gap = 18.0;

    dropzone::show(ui, state, args.dragging, 64.0);
    ui.add_space(gap - 8.0);

    let row_h = 520.0;
    ui.horizontal_top(|ui| {
        let left = ((width - gap) * 0.40).max(340.0);
        ui.allocate_ui_with_layout(egui::vec2(left, row_h), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(left);
            let sample = args.preview.filter(|p| p.format == state.settings.format).map(|p| (p.input_bytes, p.output_bytes));
            settings_panel::show(ui, state, row_h - 40.0, sample);
        });
        ui.add_space(gap - ui.spacing().item_spacing.x); // set spacing would leak into the cards
        let right = ui.available_width();
        ui.allocate_ui_with_layout(egui::vec2(right, row_h), egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(right);
            preview_panel::show(ui, state, args.preview, args.preview_loading, args.preview_error, args.view, row_h - 40.0);
        });
    });
    ui.add_space(gap - 8.0);

    let action = file_table::show(ui, state);
    ui.add_space(8.0);
    status_bar::show(ui, state);
    action
}
