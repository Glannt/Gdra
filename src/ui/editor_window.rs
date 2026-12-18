//! Image editor (SPEC S04): parameters for resize, rotate, flip, grayscale and output, applied to every chosen
//! image as a new file. Opened from Tools › Edit… on the wheel.
use crate::{domain::{context::FileContext, registry::{Descriptor, EditParams, Op}}, models::conversion::OutputFormat, ui::{i18n::tr, icons, theme, widgets}};
use eframe::egui;

pub struct EditorWindow { op: Descriptor, files: FileContext, p: EditParams, by_side: bool }

pub enum Reply { Keep, Cancel, Run(Descriptor, FileContext) }

impl EditorWindow {
    pub fn new(op: Descriptor, files: FileContext) -> Self { Self { op, files, p: EditParams::default(), by_side: false } }

    pub fn show(&mut self, root: &egui::Context) -> Reply {
        let mut reply = Reply::Keep;
        let n = self.files.items.len();
        let builder = egui::ViewportBuilder::default().with_title(tr("Edit images", "Chỉnh sửa ảnh"))
            .with_inner_size([440.0, 470.0]).with_resizable(false).with_always_on_top();
        root.show_viewport_immediate(egui::ViewportId::from_hash_of("gdra-editor"), builder, |ui, _| {
            if ui.ctx().input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) { reply = Reply::Cancel; }
            egui::Frame::new().fill(theme::bg()).inner_margin(16).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.spacing_mut().item_spacing.y = 8.0;
                let first = self.files.items.first().map(|i| i.name.as_str()).unwrap_or("");
                ui.label(theme::bold(if n == 1 { first.to_string() } else { format!("{n} {}", tr("images", "ảnh")) }.as_str(), 15.0));
                let p = &mut self.p;
                let line = |ui: &mut egui::Ui, label: &str, add: &mut dyn FnMut(&mut egui::Ui)| {
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(egui::vec2(110.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |ui| { ui.set_min_width(110.0); ui.label(theme::muted(label, 12.5)); });
                        add(ui);
                    });
                };
                line(ui, tr("Size", "Kích thước"), &mut |ui| {
                    if widgets::chip(ui, tr("Percent", "Phần trăm"), !self.by_side).clicked() { self.by_side = false; }
                    if widgets::chip(ui, tr("Longest side", "Cạnh dài nhất"), self.by_side).clicked() { self.by_side = true; }
                });
                if self.by_side {
                    if p.max_side == 0 { p.max_side = 1920; }
                    line(ui, "", &mut |ui| { ui.add(egui::DragValue::new(&mut p.max_side).range(16..=30_000).suffix(" px")); ui.label(theme::muted(tr("never enlarges", "không phóng to"), 11.5)); });
                } else {
                    p.max_side = 0;
                    line(ui, "", &mut |ui| { ui.add(egui::Slider::new(&mut p.scale_pct, 1..=400).suffix(" %")); });
                }
                line(ui, tr("Rotate", "Xoay"), &mut |ui| {
                    for (deg, t) in [(0, "0°"), (90, "90°"), (180, "180°"), (270, "270°")] { if widgets::chip(ui, t, p.rotate == deg).clicked() { p.rotate = deg; } }
                });
                line(ui, tr("Flip", "Lật"), &mut |ui| {
                    ui.checkbox(&mut p.flip_h, tr("Horizontal", "Ngang"));
                    ui.checkbox(&mut p.flip_v, tr("Vertical", "Dọc"));
                });
                line(ui, tr("Colour", "Màu"), &mut |ui| { ui.checkbox(&mut p.gray, tr("Grayscale", "Ảnh xám")); });
                line(ui, tr("Format", "Định dạng"), &mut |ui| {
                    let name = |f: OutputFormat| if f == OutputFormat::Same { tr("Keep", "Giữ nguyên").to_string() } else { f.label().to_string() };
                    egui::ComboBox::from_id_salt("edit-format").selected_text(name(p.format)).width(140.0).show_ui(ui, |ui| {
                        for f in std::iter::once(OutputFormat::Same).chain(OutputFormat::ALL) { ui.selectable_value(&mut p.format, f, name(f)); }
                    });
                });
                line(ui, tr("Quality", "Chất lượng"), &mut |ui| { ui.add(egui::Slider::new(&mut p.quality, 1..=100)); });
                ui.add_space(6.0);
                ui.label(theme::muted(tr("Each image is saved as a new file next to it (\"-edited\"). Originals stay as they are.",
                    "Mỗi ảnh được lưu thành file mới cạnh file gốc (\"-sửa\"). File gốc giữ nguyên."), 12.0));
                let invalid = self.p.validate().err();
                let noop = self.p.is_noop();
                if let Some(e) = invalid { ui.label(egui::RichText::new(e).color(theme::danger()).size(12.0)); }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        let ok = invalid.is_none() && !noop;
                        if widgets::primary_button(ui, icons::zap(), tr("Apply", "Áp dụng"), egui::vec2(120.0, 34.0), ok).clicked() {
                            reply = Reply::Run(Descriptor { op: Op::Edit(self.p), ..self.op }, self.files.clone());
                        }
                        if widgets::secondary_button(ui, icons::close(), tr("Cancel", "Huỷ"), egui::vec2(100.0, 34.0), true).clicked() { reply = Reply::Cancel; }
                    });
                });
            });
        });
        reply
    }
}
