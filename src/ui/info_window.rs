//! File information window (SPEC S11), opened from the wheel's Actions ring.
use crate::{domain::info::{self, Field}, ui::{i18n::{pick, tr}, icons, theme, widgets}};
use eframe::egui;
use std::{path::PathBuf, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};

type Slot = Arc<Mutex<Option<Vec<Field>>>>;

/// `pending` holds the media probe result while a worker thread reads it; closing the window cancels the probe.
/// `at`: where the window opens, fixed on the first frame (see `widgets::child_pos`).
pub struct InfoWindow { path: PathBuf, fields: Vec<Field>, copied: Option<usize>, pending: Option<Slot>, cancel: Arc<AtomicBool>, at: Option<egui::Pos2> }

pub enum Reply { Keep, Close, StripMetadata(PathBuf) }

/// UI words for the section and field keys of `domain::info`.
fn vi(k: &str) -> &str {
    match k {
        "General" => "Chung", "File system" => "Hệ thống tệp", "Image" => "Ảnh", "Embedded metadata" => "Metadata trong tệp",
        "Name" => "Tên", "Type" => "Loại", "Path" => "Đường dẫn", "Size" => "Dung lượng", "Created" => "Tạo lúc",
        "Modified" => "Sửa lúc", "Accessed" => "Mở lúc", "Read-only" => "Chỉ đọc", "Dimensions" => "Kích thước",
        "Camera make" => "Hãng máy", "Camera model" => "Đời máy", "Taken" => "Chụp lúc", "Author" => "Tác giả",
        "Location (GPS)" => "Vị trí (GPS)", "EXIF block" => "Khối EXIF", "Present" => "Có", "None" => "Không", "Yes" => "Có", "No" => "Không",
        "Media" => "Đa phương tiện", "Container" => "Định dạng chứa", "Duration" => "Thời lượng", "Bit rate" => "Tốc độ bit",
        "Streams" => "Luồng", "Audio" => "Âm thanh", "Video" => "Video", "Subtitle" => "Phụ đề", "Data" => "Dữ liệu",
        "Attachment" => "Đính kèm", "Cover art" => "Ảnh bìa", "Error" => "Lỗi", "Reading…" => "Đang đọc…",
        "Title" => "Tiêu đề", "Artist" => "Nghệ sĩ", "Not a readable media file" => "Không đọc được tệp media", "Took too long to read" => "Đọc quá lâu, đã dừng",
        "Install FFmpeg (Settings › Advanced) to see streams" => "Cài FFmpeg (Cài đặt › Nâng cao) để xem các luồng",
        k => k,
    }
}

impl InfoWindow {
    pub fn new(path: PathBuf) -> Self {
        let mut fields = info::read(&path);
        let cancel = Arc::new(AtomicBool::new(false));
        let mut pending = None;
        if info::is_media(&path) {
            fields.push(("Media", "Streams", "Reading…".into()));
            let slot: Slot = Arc::default();
            let (p, c, s) = (path.clone(), cancel.clone(), slot.clone());
            std::thread::spawn(move || { let v = info::media(&p, &c); *s.lock().unwrap_or_else(|e| e.into_inner()) = Some(v); });
            pending = Some(slot);
        }
        Self { fields, path, copied: None, pending, cancel, at: None }
    }

    pub fn show(&mut self, root: &egui::Context) -> Reply {
        let mut reply = Reply::Keep;
        if let Some(slot) = &self.pending {
            let done = slot.lock().unwrap_or_else(|e| e.into_inner()).take();
            match done {
                Some(v) => { self.fields.retain(|f| f.2 != "Reading…"); self.fields.extend(v); self.pending = None; }
                None => root.request_repaint_after(Duration::from_millis(100)),
            }
        }
        let name = self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let builder = egui::ViewportBuilder::default().with_title(format!("{} — {name}", tr("File info", "Thông tin tệp")))
            .with_inner_size([520.0, 560.0]).with_min_inner_size([380.0, 300.0]).with_always_on_top();
        let builder = builder.with_position(*self.at.get_or_insert_with(|| widgets::child_pos(root)));
        root.show_viewport_immediate(egui::ViewportId::from_hash_of("gdra-info"), builder, |ui, _| {
            if ui.ctx().input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) { reply = Reply::Close; }
            egui::Frame::new().fill(theme::bg()).inner_margin(16).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.label(theme::bold(name.as_str(), 17.0));
                ui.add_space(8.0);
                let has_meta = self.fields.iter().any(|f| f.0 == "Embedded metadata" && f.1 == "EXIF block" && f.2 != "None");
                egui::ScrollArea::vertical().max_height(ui.available_height() - 48.0).show(ui, |ui| {
                    let mut section = "";
                    for (k, (sec, field, value)) in self.fields.iter().enumerate() {
                        if *sec != section {
                            section = sec;
                            ui.add_space(8.0);
                            ui.label(theme::bold(pick(sec, vi(sec)), 13.0).color(theme::accent_text()));
                            ui.add_space(2.0);
                        }
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(egui::vec2(130.0, 22.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.set_min_width(130.0);
                                ui.label(theme::muted(pick(field, vi(field)), 12.5));
                            });
                            // Sizes read "(26774 bytes)"; vi has no plural.
                            let shown = pick(value, vi(value)).replace(" bytes", tr(" bytes", " byte"));
                            let copied = self.copied == Some(k);
                            if widgets::ghost_icon(ui, if copied { icons::eye() } else { icons::link() }, tr("Copy value", "Copy giá trị")).clicked() {
                                ui.ctx().copy_text(value.clone());
                                self.copied = Some(k);
                            }
                            ui.add(egui::Label::new(egui::RichText::new(shown).size(13.0).color(theme::fg())).wrap());
                        });
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if has_meta && widgets::secondary_button(ui, icons::trash(), tr("Remove metadata (new file)", "Xoá metadata (tạo tệp mới)"), egui::vec2(230.0, 32.0), true)
                        .on_hover_text(tr("Writes a copy with pixels only: EXIF, GPS, XMP and text chunks are dropped. JPEG is re-encoded at quality 95.",
                            "Tạo bản sao chỉ có điểm ảnh: bỏ EXIF, GPS, XMP và các khối chữ. JPEG được nén lại ở chất lượng 95."))
                        .clicked() { reply = Reply::StripMetadata(self.path.clone()); }
                    if widgets::secondary_button(ui, icons::close(), tr("Close", "Đóng"), egui::vec2(100.0, 32.0), true).clicked() { reply = Reply::Close; }
                });
            });
        });
        reply
    }
}

impl Drop for InfoWindow {
    fn drop(&mut self) { self.cancel.store(true, Ordering::Relaxed); }
}
