//! Job Manager (SPEC S12) and the result toast with Undo (S13).
use crate::{domain::jobs::{Jobs, Status}, ui::{i18n::{pick, tr}, icons, theme, widgets}, utils};
use eframe::egui::{self, Color32};
use std::time::{Duration, Instant};

pub const UNDO_WINDOW: Duration = Duration::from_secs(10);

fn status(s: Status) -> (&'static str, Color32) {
    match s {
        Status::Running => (tr("Running", "Đang chạy"), theme::warning()),
        Status::Succeeded => (tr("Done", "Xong"), theme::green_text()),
        Status::Partial => (tr("Partly done", "Xong một phần"), theme::warning()),
        Status::Failed => (tr("Failed", "Lỗi"), theme::danger()),
        Status::Cancelled => (tr("Cancelled", "Đã huỷ"), theme::fg_muted()),
    }
}

pub fn show(ui: &mut egui::Ui, jobs: &mut Jobs, notice: &mut Option<String>) {
    ui.label(theme::bold(tr("Jobs", "Tác vụ"), 22.0));
    ui.label(theme::muted(tr("Work started from the wheel. Originals are never changed; results are new files next to them.",
        "Các việc chạy từ vòng thao tác. File gốc không bao giờ bị sửa; kết quả là file mới nằm cạnh file gốc."), 13.0));
    ui.add_space(12.0);
    if jobs.list.is_empty() {
        widgets::card(ui, |ui| { ui.label(theme::muted(tr("No jobs yet. In Explorer, drag a file and tap Shift.",
            "Chưa có tác vụ. Trong Explorer, kéo một file rồi bấm Shift."), 14.0)); });
        return;
    }
    let mut undo = None;
    for job in jobs.list.iter().rev() {
        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::bold(pick(job.descriptor.label.0, job.descriptor.label.1), 15.0)).on_hover_text(job.descriptor.id);
                let (text, color) = status(job.status);
                widgets::pill(ui, text, color, theme::surface_alt());
                let ok = job.items.iter().filter(|i| i.output.is_ok()).count();
                ui.label(theme::muted(format!("{ok}/{}", job.total), 13.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if job.status == Status::Running && widgets::secondary_button(ui, icons::close(), tr("Cancel", "Huỷ"), egui::vec2(90.0, 28.0), true).clicked() { job.cancel(); }
                    if !job.undo.is_empty() && !job.undone && job.status != Status::Running
                        && widgets::secondary_button(ui, icons::trash(), tr("Undo", "Hoàn tác"), egui::vec2(110.0, 28.0), true).clicked() { undo = Some(job.id); }
                    if let Some(out) = job.items.iter().find_map(|i| i.output.as_ref().ok())
                        && widgets::secondary_button(ui, icons::folder(), tr("Show", "Mở"), egui::vec2(80.0, 28.0), true).clicked() { utils::os::reveal(out); }
                });
            });
            if job.status == Status::Running { ui.add(egui::ProgressBar::new(job.progress()).desired_height(6.0)); }
            if job.undone { ui.label(theme::muted(tr("Undone: results sent to the Recycle Bin", "Đã hoàn tác: kết quả đã vào Thùng rác"), 12.0)); }
            for item in job.items.iter().filter(|i| i.output.is_err()) {
                let name = item.input.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                ui.label(egui::RichText::new(format!("• {name}: {}", item.output.as_ref().err().map_or("", |e| e.as_str()))).color(theme::danger()).size(12.0));
            }
        });
        ui.add_space(8.0);
    }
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
    let size = egui::vec2(380.0, 74.0);
    let pos = utils::os::work_area(root.pixels_per_point()).map_or(egui::pos2(40.0, 40.0), |a| a.max - size - egui::vec2(16.0, 16.0));
    let builder = egui::ViewportBuilder::default().with_title("Gdra").with_inner_size(size).with_position(pos).with_decorations(false)
        .with_always_on_top().with_taskbar(false).with_active(false).with_resizable(false);
    let mut close = false;
    let mut note = None;
    let mut undo = None;
    root.show_viewport_immediate(egui::ViewportId::from_hash_of("gdra-toast"), builder, |ctx, _| {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::surface()).stroke(egui::Stroke::new(1.0, theme::green())).inner_margin(12)).show(ctx, |ui| {
            match t {
                Toast::Text(s, _) => { ui.label(theme::bold(s.as_str(), 13.0)); }
                Toast::Job(id, _) => {
                    let Some(job) = jobs.list.iter().find(|j| j.id == *id) else { close = true; return };
                    let ok = job.items.iter().filter(|i| i.output.is_ok()).count();
                    let (text, color) = status(job.status);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(format!("{} · {}", pick(job.descriptor.label.0, job.descriptor.label.1), text)).color(color).strong());
                        ui.label(theme::muted(format!("{ok}/{}", job.total), 12.0));
                    });
                    ui.horizontal(|ui| {
                        let (id, can_undo) = (job.id, job.undo_open(UNDO_WINDOW));
                        let first = job.items.iter().find_map(|i| i.output.as_ref().ok()).cloned();
                        if can_undo && ui.button(tr("Undo", "Hoàn tác")).clicked() { undo = Some(id); }
                        if let Some(out) = first && ui.button(tr("Show", "Mở")).clicked() { utils::os::reveal(&out); }
                        if ui.button(tr("Close", "Đóng")).clicked() { close = true; }
                    });
                }
            }
        });
    });
    if let Some(id) = undo { note = Some(undo_text(jobs.undo(id))); }
    if let Some(n) = note { *toast = Some(Toast::Text(n, Instant::now())); }
    else if close { *toast = None; }
    root.request_repaint_after(Duration::from_millis(250));
}
