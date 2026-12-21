//! Image editor (SPEC S04): parameters for resize, rotate, flip, grayscale and output, applied to every chosen
//! image as a new file. Opened from Tools › Edit… on the wheel.
use crate::{domain::{context::FileContext, registry::{Descriptor, EditParams, Op}}, models::conversion::OutputFormat, ui::{i18n::tr, icons, theme, widgets}};
use eframe::egui;

/// Preview source: the first image, decoded off the UI thread and shrunk to `THUMB` px, with its real size.
type Thumb = Option<(image::DynamicImage, (u32, u32))>;
const THUMB: u32 = 360;

pub struct EditorWindow {
    op: Descriptor, files: FileContext, p: EditParams, by_side: bool,
    loading: Option<std::sync::mpsc::Receiver<Thumb>>,
    thumb: Thumb,
    /// Texture of `thumb` with these parameters applied; rebuilt when they change.
    tex: Option<(EditParams, egui::TextureHandle)>,
    /// Where the window opens, fixed on the first frame (see `widgets::child_pos`).
    at: Option<egui::Pos2>,
}

pub enum Reply { Keep, Cancel, Run(Descriptor, FileContext) }

impl EditorWindow {
    pub fn new(op: Descriptor, files: FileContext) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        if let Some(path) = files.items.first().map(|i| i.path.clone()) {
            std::thread::spawn(move || {
                let thumb = crate::engine::decoder::decode(&path).ok().map(|img| { let size = (img.width(), img.height()); (img.thumbnail(THUMB, THUMB), size) });
                let _ = tx.send(thumb);
            });
        }
        Self { op, files, p: EditParams::default(), by_side: false, loading: Some(rx), thumb: None, tex: None, at: None }
    }

    /// The first image with the current rotate/flip/grayscale, and "original → result" size. Resize is shown only as numbers.
    fn preview(&mut self, ui: &mut egui::Ui) {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(t) => { self.thumb = t; self.loading = None; }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.loading = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => ui.ctx().request_repaint_after(std::time::Duration::from_millis(50)),
            }
        }
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 170.0), egui::Sense::hover());
        let painter = ui.painter();
        painter.rect_filled(rect, 8, theme::surface_alt());
        let Some((thumb, (w, h))) = &self.thumb else {
            let text = if self.loading.is_some() { tr("Loading preview…", "Đang tải xem trước…") } else { tr("No preview for this file", "Không xem trước được file này") };
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(12.0), theme::fg_muted());
            return;
        };
        let look = EditParams { scale_pct: 100, max_side: 0, ..self.p };
        if self.tex.as_ref().map(|t| t.0) != Some(look) {
            let img = crate::domain::exec::edit(thumb.clone(), &look).to_rgba8();
            let color = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            self.tex = Some((look, ui.ctx().load_texture("gdra-edit-preview", color, egui::TextureOptions::LINEAR)));
        }
        let Some((_, tex)) = &self.tex else { return };
        let size = tex.resolution_vec2();
        let fit = ((rect.width() - 16.0) / size.x).min((rect.height() - 30.0) / size.y);
        let shown = egui::Rect::from_center_size(rect.center() - egui::vec2(0.0, 7.0), size * fit);
        painter.image(tex.id(), shown, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
        let (ow, oh) = crate::domain::exec::edit_size(*w, *h, &self.p);
        painter.text(rect.center_bottom() - egui::vec2(0.0, 5.0), egui::Align2::CENTER_BOTTOM, format!("{w} × {h}  →  {ow} × {oh} px"), egui::FontId::proportional(11.5), theme::fg_muted());
    }

    pub fn show(&mut self, root: &egui::Context) -> Reply {
        let mut reply = Reply::Keep;
        let n = self.files.items.len();
        let builder = egui::ViewportBuilder::default().with_title(tr("Edit images", "Chỉnh sửa ảnh"))
            .with_inner_size([440.0, 650.0]).with_resizable(false).with_always_on_top();
        let builder = builder.with_position(*self.at.get_or_insert_with(|| widgets::child_pos(root)));
        root.show_viewport_immediate(egui::ViewportId::from_hash_of("gdra-editor"), builder, |ui, _| {
            if ui.ctx().input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) { reply = Reply::Cancel; }
            egui::Frame::new().fill(theme::bg()).inner_margin(16).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.spacing_mut().item_spacing.y = 8.0;
                let first = self.files.items.first().map(|i| i.name.as_str()).unwrap_or("");
                ui.label(theme::bold(if n == 1 { first.to_string() } else { format!("{n} {}", tr("images", "ảnh")) }.as_str(), 15.0));
                self.preview(ui);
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
