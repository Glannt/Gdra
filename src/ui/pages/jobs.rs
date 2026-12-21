//! Job Manager (SPEC S12) and the result toast with Undo (S13).
use crate::{domain::jobs::{Jobs, Status}, ui::{i18n::{pick, tr}, icons, theme, widgets}, utils};
use eframe::egui::{self, Color32};
use std::time::{Duration, Instant};

pub const UNDO_WINDOW: Duration = Duration::from_secs(10);

/// Job title: the wheel's short label ("MP3", "90° right") with what it does ("Convert to MP3", "Rotate › 90° right").
fn title(d: &crate::domain::registry::Descriptor) -> String {
    let label = pick(d.label.0, d.label.1);
    match d.group {
        _ if d.mode == crate::domain::registry::Mode::Convert => format!("{} {label}", tr("Convert to", "Chuyển sang")),
        Some(g) => format!("{} › {label}", pick(g.0, g.1)),
        None => label.to_string(),
    }
}

/// A job error from the domain in the UI language. The domain returns short English keys; anything else
/// (an OS message, already localized by Windows) is shown as is.
pub fn reason(e: &str) -> &str {
    let vi = match e {
        "Needs FFmpeg" => "Cần FFmpeg",
        "Not a readable audio file" => "Không đọc được tệp âm thanh",
        "Conversion failed" => "Chuyển đổi thất bại",
        "Took too long" => "Quá lâu, đã dừng",
        "No audio stream" => "Không có luồng âm thanh",
        "Output failed validation" => "Tệp kết quả không hợp lệ",
        "Cancelled" => "Đã huỷ",
        "File changed or missing since it was picked" => "Tệp đã đổi hoặc không còn từ lúc chọn",
        "Processing crashed" => "Xử lý bị lỗi",
        "Already in that folder" => "Đã ở trong thư mục đó",
        _ => return e,
    };
    pick(e, vi)
}

fn status(s: Status) -> (&'static str, Color32) {
    match s {
        Status::Queued => (tr("Waiting", "Đang chờ"), theme::fg_muted()),
        Status::Validating => (tr("Checking files", "Đang kiểm tra tệp"), theme::warning()),
        Status::Running => (tr("Running", "Đang chạy"), theme::warning()),
        Status::Succeeded => (tr("Done", "Xong"), theme::accent_text()),
        Status::Partial => (tr("Partly done", "Xong một phần"), theme::warning()),
        Status::Failed => (tr("Failed", "Lỗi"), theme::danger()),
        Status::Cancelled => (tr("Cancelled", "Đã huỷ"), theme::fg_muted()),
    }
}

pub fn show(ui: &mut egui::Ui, jobs: &mut Jobs, notice: &mut Option<String>) {
    ui.label(theme::bold(tr("Jobs", "Tác vụ"), 17.0));
    ui.label(theme::muted(tr("Work started from the wheel. Originals are never changed; results are new files next to them.",
        "Các việc chạy từ vòng thao tác. File gốc không bao giờ bị sửa; kết quả là file mới nằm cạnh file gốc."), 13.0));
    ui.add_space(12.0);
    if jobs.list.is_empty() {
        widgets::card(ui, |ui| { ui.label(theme::muted(tr("No jobs yet. In Explorer, drag a file and tap Shift.",
            "Chưa có tác vụ. Trong Explorer, kéo một file rồi bấm Shift."), 14.0)); });
        return;
    }
    let (mut undo, mut retry) = (None, None);
    for job in jobs.list.iter().rev() {
        let failed = jobs.retryable(job.id).len();
        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::bold(title(&job.descriptor), 15.0)).on_hover_text(job.descriptor.id);
                let (text, color) = status(job.status);
                widgets::pill(ui, text, color, theme::surface_alt());
                let ok = job.items.iter().filter(|i| i.output.is_ok()).count();
                ui.label(theme::muted(format!("{ok}/{}", job.total), 13.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if job.status.active() && widgets::secondary_button(ui, icons::close(), tr("Cancel", "Huỷ"), egui::vec2(90.0, 28.0), true).clicked() { job.cancel(); }
                    if !job.undo.is_empty() && !job.undone && !job.status.active()
                        && widgets::secondary_button(ui, icons::trash(), tr("Undo", "Hoàn tác"), egui::vec2(110.0, 28.0), true).clicked() { undo = Some(job.id); }
                    if failed > 0 && widgets::secondary_button(ui, icons::convert(), &format!("{} ({failed})", tr("Retry failed", "Thử lại lỗi")), egui::vec2(150.0, 28.0), true).clicked() { retry = Some(job.id); }
                    if let Some(out) = job.items.iter().find_map(|i| i.output.as_ref().ok())
                        && widgets::secondary_button(ui, icons::folder(), tr("Show", "Mở"), egui::vec2(80.0, 28.0), true).clicked() { utils::os::reveal(out); }
                });
            });
            if job.status.active() { ui.add(egui::ProgressBar::new(job.progress()).desired_height(6.0)); }
            if job.undone { ui.label(theme::muted(tr("Undone: results sent to the Recycle Bin", "Đã hoàn tác: kết quả đã vào Thùng rác"), 12.0)); }
            for item in job.items.iter().filter(|i| i.output.is_err()) {
                let name = item.input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                ui.label(egui::RichText::new(format!("• {name}: {}", item.output.as_ref().err().map_or("", |e| reason(e)))).color(theme::danger()).size(12.0));
            }
        });
        ui.add_space(8.0);
    }
    if let Some(id) = retry { jobs.retry(id); }
    if let Some(id) = undo { *notice = Some(undo_text(jobs.undo(id))); }
}

fn undo_text(r: Result<usize, String>) -> String {
    match r { Ok(n) => format!("{} {n}", tr("Undone:", "Đã hoàn tác:")), Err(e) => format!("{} {e}", tr("Not undone:", "Không hoàn tác được:")) }
}

pub enum Toast { Job(u64, Instant), Text(String, Instant) }

/// Small topmost window at the bottom-right of the screen for a few seconds after a job (or a notice).
pub fn toast(root: &egui::Context, jobs: &mut Jobs, toast: &mut Option<Toast>) {
    let Some(t) = toast else { return };
    let started = match t { Toast::Job(_, s) | Toast::Text(_, s) => *s };
    if started.elapsed() > UNDO_WINDOW { *toast = None; return; }
    // What to show, read before the window borrows `jobs`.
    let (title, detail, color, job) = match t {
        Toast::Text(s, _) => (s.clone(), String::new(), theme::fg(), None),
        Toast::Job(id, _) => {
            let Some(job) = jobs.list.iter().find(|j| j.id == *id) else { *toast = None; return };
            let ok = job.items.iter().filter(|i| i.output.is_ok()).count();
            let (text, color) = status(job.status);
            let first = job.items.iter().find_map(|i| i.output.as_ref().ok()).cloned();
            let err = job.items.iter().find_map(|i| i.output.as_ref().err()).cloned();
            let detail = match (&first, err) {
                (_, Some(e)) => reason(&e).to_string(),
                (Some(p), None) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                _ => String::new(),
            };
            (format!("{} · {text} · {ok}/{}", title(&job.descriptor), job.total), detail, color,
             Some((job.id, job.undo_open(UNDO_WINDOW), first)))
        }
    };
    // The window takes the height its content measured last frame, so buttons are never cut.
    let fit = egui::Id::unique("gdra-toast-height");
    let size = egui::vec2(400.0, root.data(|d| d.get_temp::<f32>(fit)).unwrap_or(if job.is_some() { 130.0 } else { 60.0 }));
    let pos = utils::os::work_area(root.pixels_per_point()).map_or(egui::pos2(40.0, 40.0), |a| a.max - size - egui::vec2(16.0, 16.0));
    let builder = egui::ViewportBuilder::default().with_title("Gdra notice").with_inner_size(size).with_position(pos).with_decorations(false)
        .with_always_on_top().with_taskbar(false).with_active(false).with_resizable(false);
    let (mut close, mut undo) = (false, None);
    root.show_viewport_immediate(egui::ViewportId::from_hash_of("gdra-toast"), builder, |ui, _| {
        let frame = egui::Frame::new().fill(theme::surface()).stroke(egui::Stroke::new(1.0, theme::border())).inner_margin(egui::Margin::symmetric(14, 10));
        let shown = frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.0, color);
                ui.add(egui::Label::new(theme::bold(title.as_str(), 13.5)).truncate());
            });
            if !detail.is_empty() { ui.add(egui::Label::new(theme::muted(detail.as_str(), 12.0)).truncate()); }
            if let Some((id, can_undo, first)) = &job {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let b = egui::vec2(96.0, 26.0);
                    if widgets::secondary_button(ui, icons::close(), tr("Close", "Đóng"), b, true).clicked() { close = true; }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if let Some(out) = first && widgets::secondary_button(ui, icons::folder(), tr("Show", "Mở"), b, true).clicked() { utils::os::reveal(out); }
                        if *can_undo && widgets::secondary_button(ui, icons::trash(), tr("Undo", "Hoàn tác"), egui::vec2(116.0, 26.0), true).clicked() { undo = Some(*id); }
                    });
                });
            }
        });
        let h = shown.response.rect.height().ceil();
        if (h - size.y).abs() > 0.5 { ui.ctx().data_mut(|d| d.insert_temp(fit, h)); root.data_mut(|d| d.insert_temp(fit, h)); root.request_repaint(); }
    });
    if let Some(id) = undo { *toast = Some(Toast::Text(undo_text(jobs.undo(id)), Instant::now())); }
    else if close { *toast = None; }
    root.request_repaint_after(Duration::from_millis(250));
}

