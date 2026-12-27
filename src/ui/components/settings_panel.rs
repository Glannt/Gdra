use crate::ui::i18n::tr;
use eframe::egui::{self, Stroke};
use crate::{models::conversion::{Compression, OutputFormat}, state::app_state::AppState, ui::{icons, theme, widgets}};

/// `sample`: input and output bytes of the image the preview encoded with the current format, for the size estimate.
pub fn show(ui: &mut egui::Ui, state: &mut AppState, min_height: f32, sample: Option<(u64, u64)>) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height(min_height);
        ui.horizontal(|ui| {
            widgets::icon(ui, icons::sliders(), 18.0, theme::fg_muted());
            ui.label(theme::bold(if state.settings.format == OutputFormat::Same { tr("Compression Settings", "Cài đặt nén") } else { tr("Conversion Settings", "Cài đặt chuyển đổi") }, 15.0));
        });
        ui.add_space(8.0);

        // Compress tab keeps each file's own format; the Convert tab picks one.
        let compress = state.settings.format == OutputFormat::Same;
        if !compress {
            ui.label(theme::muted(tr("Output Format", "Định dạng đầu ra"), 12.0));
            ui.horizontal_wrapped(|ui| {
                for f in OutputFormat::ALL {
                    if widgets::chip(ui, f.label(), state.settings.format == f).clicked() { state.set_format(f); }
                }
            });
            ui.add_space(6.0);
        } else {
            ui.label(theme::muted(tr("Each image keeps its own format. A result larger than the original is replaced by the original.", "Mỗi ảnh giữ nguyên định dạng. Kết quả lớn hơn bản gốc sẽ được thay bằng bản gốc."), 11.0));
            ui.add_space(6.0);
        }

        presets(ui, state);
        ui.label(theme::muted(tr("Compression", "Mức nén"), 12.0));
        ui.horizontal(|ui| {
            let c = state.settings.compression;
            if widgets::chip(ui, tr("Balanced", "Cân bằng"), c == Compression::Balanced).on_hover_text(tr("Fast, one encode at the chosen quality", "Nhanh, nén một lần theo chất lượng đã chọn")).clicked() {
                state.settings.compression = Compression::Balanced;
            }
            if widgets::chip(ui, tr("Smallest", "Nhỏ nhất"), c == Compression::Smallest).on_hover_text(tr("Slowest encoder effort; WebP also tries lossless and keeps the smaller file", "Nén kỹ nhất; WebP thử thêm lossless và giữ file nhỏ hơn")).clicked() {
                state.settings.compression = Compression::Smallest;
            }
            if widgets::chip(ui, tr("Target size", "Dung lượng mục tiêu"), matches!(c, Compression::TargetKb(_))).on_hover_text(tr("Best quality that fits under a size limit", "Chất lượng cao nhất mà vẫn dưới giới hạn dung lượng")).clicked() {
                state.settings.compression = Compression::TargetKb(state.target_kb);
            }
        });
        if let Compression::TargetKb(_) = state.settings.compression {
            ui.horizontal(|ui| {
                ui.label(theme::bold(tr("Max size per image", "Tối đa mỗi ảnh"), 13.0));
                if ui.add(egui::DragValue::new(&mut state.target_kb).range(5..=50_000).suffix(" KB").speed(5.0)).changed() {
                    state.settings.compression = Compression::TargetKb(state.target_kb);
                }
            });
            ui.label(theme::muted(tr("Quality is picked automatically; images that can't fit use quality 1.", "Chất lượng được chọn tự động; ảnh không vừa sẽ dùng chất lượng 1."), 11.0));
        }
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label(theme::bold(format!("{}: {}%", tr("Quality", "Chất lượng"), state.settings.quality), 13.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(theme::bold(format!("{}%", state.settings.quality), 13.0).color(theme::accent_text()));
            });
        });
        ui.spacing_mut().slider_width = ui.available_width();
        let f = state.settings.format;
        let manual = !matches!(state.settings.compression, Compression::TargetKb(_)) && (f == OutputFormat::Same || f.lossy());
        ui.add_enabled(manual, egui::Slider::new(&mut state.settings.quality, 1..=100).show_value(false));
        if !(f == OutputFormat::Same || f.lossy()) { ui.label(theme::muted(tr("Lossless format: quality has no effect.", "Định dạng lossless: chất lượng không có tác dụng."), 11.0)); }
        if f == OutputFormat::Jpeg { ui.label(theme::muted(tr("JPG has no transparency: transparent areas become white.", "JPG không có nền trong suốt: vùng trong suốt sẽ thành màu trắng."), 11.0)); }
        ui.horizontal(|ui| {
            ui.label(theme::muted(tr("Smaller file", "File nhỏ hơn"), 11.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(theme::muted(tr("Best quality", "Chất lượng tốt nhất"), 11.0)));
        });
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label(theme::bold(tr("Resize (Optional)", "Đổi kích thước (tuỳ chọn)"), 13.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { widgets::toggle(ui, &mut state.resize_enabled); });
        });
        if state.resize_enabled {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 40.0) / 2.0;
                size_box(ui, tr("Max Width", "Rộng tối đa"), &mut state.resize_w, w);
                widgets::icon(ui, icons::link(), 16.0, theme::accent_text()).on_hover_text(tr("Aspect ratio is always kept", "Luôn giữ tỉ lệ khung hình"));
                size_box(ui, tr("Max Height", "Cao tối đa"), &mut state.resize_h, w);
            });
        }
        ui.add_space(4.0);

        egui::Frame::new().fill(theme::surface_alt()).stroke(Stroke::new(1.0, theme::border())).corner_radius(10)
            .inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::CollapsingHeader::new(theme::bold(tr("Advanced Options", "Tuỳ chọn nâng cao"), 13.0)).id_salt("advanced").show(ui, |ui| advanced(ui, state));
            });

        if let Some(out) = sample.and_then(|(i, o)| state.estimate_output(i, o)) {
            let total: u64 = state.files.iter().map(|f| f.size_bytes).sum();
            let change = (out as f64 / total.max(1) as f64 - 1.0) * 100.0;
            ui.add_space(6.0);
            ui.label(theme::bold(format!("{} ≈ {}  ({:+.0}%)", tr("Estimated output", "Ước tính kết quả"), crate::utils::format::bytes(out), change), 12.5));
            ui.label(theme::muted(format!("{} {} · {}", state.files.len(), tr("images", "ảnh"), tr("based on the previewed image", "dựa trên ảnh đang xem trước")), 11.0));
        }
        ui.add_space(10.0);
        let size = egui::vec2(180.0, 30.0); // fixed width, not stretched across the panel
        if state.is_running {
            ui.add(egui::ProgressBar::new(state.progress()).fill(theme::accent())
                .text(format!("{} / {}", state.completed + state.failed + state.skipped, state.job_total)));
            if widgets::secondary_button(ui, icons::close(), tr("Cancel", "Huỷ"), size, true).clicked() { state.cancel(); }
        } else if widgets::primary_button(ui, icons::zap(), if compress { tr("Compress Now", "Nén ngay") } else { tr("Convert Now", "Chuyển đổi ngay") }, size, !state.files.is_empty()).clicked() {
            state.start();
        }
    });
}

fn size_box(ui: &mut egui::Ui, label: &str, value: &mut u32, width: f32) {
    egui::Frame::new().fill(theme::surface_alt()).stroke(Stroke::new(1.0, theme::border())).corner_radius(8)
        .inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
            ui.set_width(width - 22.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(theme::muted(label, 11.0));
                ui.add(egui::DragValue::new(value).range(1..=20000).suffix(" px").speed(4.0));
            });
        });
}

fn advanced(ui: &mut egui::Ui, state: &mut AppState) {
    ui.add_space(4.0);
    // The quality slider above set slider_width to the full card; inside this indented box that would push the card wider.
    ui.spacing_mut().slider_width = (ui.available_width() - 60.0).max(80.0);
    ui.label(theme::muted(tr("AVIF encode speed (lower = slower, smaller file)", "Tốc độ nén AVIF (thấp = chậm hơn, file nhỏ hơn)"), 11.0));
    ui.add(egui::Slider::new(&mut state.settings.avif_speed, 1..=10));
    ui.label(theme::muted(tr("Output folder", "Thư mục đầu ra"), 11.0));
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut state.output_dir_text).hint_text(tr("Default: <image folder>/converted", "Mặc định: <thư mục ảnh>/converted"))
            .desired_width(ui.available_width() - 90.0));
        if ui.button(tr("Browse", "Chọn…")).clicked() {
            if let Some(p) = rfd::FileDialog::new().set_title(tr("Choose output folder", "Chọn thư mục đầu ra")).pick_folder() { state.output_dir_text = p.display().to_string(); }
        }
    });
    ui.checkbox(&mut state.replace_results, tr("Replace earlier results", "Thay kết quả cũ"))
        .on_hover_text(tr("The old file goes to the Recycle Bin. Your originals are never replaced.", "File cũ vào Thùng rác. Ảnh gốc không bao giờ bị thay."));
    ui.checkbox(&mut state.recursive_scan, tr("Scan subfolders when adding a folder", "Quét cả thư mục con khi thêm thư mục"));
    ui.label(theme::muted(tr("Metadata (EXIF) is not copied.", "Metadata (EXIF) không được giữ lại."), 11.0));
}

/// Preset chips: click applies, right-click deletes, "+" saves the current settings under a name.
fn presets(ui: &mut egui::Ui, state: &mut AppState) {
    use crate::state::presets::Preset;
    ui.label(theme::muted(tr("Presets", "Preset"), 12.0));
    let (mut remove, mut pick) = (None, None);
    ui.horizontal_wrapped(|ui| {
        for (i, p) in state.presets.iter().enumerate() {
            let chip = widgets::chip(ui, &p.name, p.matches(state)).on_hover_text(tr("Click to use · right-click to delete", "Bấm để dùng · chuột phải để xoá"));
            if chip.clicked() { pick = Some(p.clone()); }
            chip.context_menu(|ui| if ui.button(tr("Delete preset", "Xoá preset")).clicked() { remove = Some(i); ui.close(); });
        }
        if state.preset_draft.is_none() && ui.button("+").on_hover_text(tr("Save current settings as a preset", "Lưu cài đặt hiện tại thành preset")).clicked() {
            state.preset_draft = Some(String::new());
        }
    });
    if let Some(i) = remove { state.presets.remove(i); }
    if let Some(p) = pick { p.apply(state); }
    let Some(mut name) = state.preset_draft.take() else { return };
    let mut keep = true;
    ui.horizontal(|ui| {
        let edit = ui.add(egui::TextEdit::singleline(&mut name).hint_text(tr("Preset name", "Tên preset")).desired_width(160.0));
        if !edit.has_focus() && name.is_empty() { edit.request_focus(); }
        let ok = !name.trim().is_empty();
        if ui.add_enabled(ok, egui::Button::new(tr("Save", "Lưu"))).clicked() || (ok && edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
            let p = Preset::capture(&name, state);
            state.presets.retain(|q| q.name != p.name); // same name replaces
            state.presets.push(p);
            keep = false;
        }
        if ui.button(tr("Cancel", "Huỷ")).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) { keep = false; }
    });
    if keep { state.preset_draft = Some(name); }
}
