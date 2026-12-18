use crate::ui::i18n::{pick, tr};
use eframe::egui::{self, RichText, Stroke};
use std::sync::OnceLock;
use crate::{security::{external, quarantine, Finding, Verdict}, state::app_state::AppState, ui::{icons, theme, widgets}, utils::os};

/// Security tab: scan switches, findings in the queue, quarantine.
/// `list` is the quarantine folder's content, refreshed by the app when it may have changed.
pub fn show(ui: &mut egui::Ui, state: &mut AppState, list: &mut Vec<quarantine::Entry>) {
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        let left = (width - 18.0) * 0.45;
        ui.allocate_ui_with_layout(egui::vec2(left, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| { ui.set_width(left); settings(ui, state); });
        ui.add_space(18.0 - ui.spacing().item_spacing.x);
        let right = ui.available_width();
        ui.allocate_ui_with_layout(egui::vec2(right, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| { ui.set_width(right); queue(ui, state); });
    });
    ui.add_space(10.0);
    quarantine_card(ui, state, list);
}

fn heading(ui: &mut egui::Ui, icon: egui::ImageSource<'static>, text: &str) {
    ui.horizontal(|ui| {
        widgets::icon(ui, icon, 18.0, theme::fg_muted());
        ui.label(theme::bold(text, 15.0));
    });
    ui.add_space(6.0);
}

fn switch(ui: &mut egui::Ui, on: &mut bool, enabled: bool, title: &str, sub: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - 60.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(theme::bold(title, 13.0));
            ui.label(theme::muted(sub, 11.0));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(enabled, |ui| changed = widgets::toggle(ui, on).changed());
        });
    });
    ui.add_space(8.0);
    changed
}

fn settings(ui: &mut egui::Ui, state: &mut AppState) {
    // Looking for ClamAV starts a process; do it once.
    static CLAM: OnceLock<bool> = OnceLock::new();
    let defender = external::defender_exe().is_some();
    let clam = *CLAM.get_or_init(|| external::clamav_exe().is_some());
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        heading(ui, icons::shield(), tr("Security scan", "Quét bảo mật"));
        switch(ui, &mut state.auto_scan, true, tr("Scan images when they are added", "Tự quét ảnh khi thêm vào"),
            tr("File name, real type, code hidden in metadata, files appended after the image, decompression bombs, hash blocklist.",
               "Tên file, loại thật, mã ẩn trong metadata, file gắn sau ảnh, bom giải nén, danh sách hash chặn."));
        let off = !state.auto_scan;
        let o = &mut state.scan_opts;
        switch(ui, &mut o.defender, defender && !off, "Windows Defender",
            if defender { tr("Second opinion per file. Slower: starts one scan process per image.", "Quét thêm từng file. Chậm hơn: mỗi ảnh chạy một tiến trình quét.") }
            else { tr("Not found on this computer.", "Không tìm thấy trên máy.") });
        switch(ui, &mut o.clamav, clam && !off, "ClamAV",
            if clam { tr("Uses clamdscan (fast, needs the daemon) or clamscan.", "Dùng clamdscan (nhanh, cần daemon) hoặc clamscan.") }
            else { tr("Not found on PATH.", "Không có trong PATH.") });
        switch(ui, &mut o.deep, !off, tr("Deep scan", "Quét sâu"),
            tr("Test-decode every image in an isolated process (memory and time limits) and look for hidden messages. Slower. Odd files are always test-decoded.",
               "Giải mã thử mọi ảnh trong tiến trình cách ly (giới hạn RAM, thời gian) và tìm tin giấu. Chậm hơn. File bất thường luôn được giải mã thử."));
        ui.label(theme::muted(tr("Dangerous files are moved to quarantine right away; you can restore them.", "File nguy hiểm được chuyển ngay vào khu cách ly; bạn có thể khôi phục."), 11.0));
        ui.add_space(8.0);
        let busy = state.is_running || state.is_scanning();
        if widgets::primary_button(ui, icons::shield(), tr("Scan queue now", "Quét hàng chờ ngay"), egui::vec2(ui.available_width(), 40.0), !busy && !state.files.is_empty()).clicked() {
            state.rescan();
        }
    });
}

fn findings(ui: &mut egui::Ui, list: &[Finding]) {
    for f in list.iter().filter(|f| f.score > 0) {
        ui.label(RichText::new(format!("• {}  —  {}", pick(f.en, f.vi), f.detail)).size(11.0).color(theme::fg_muted()));
    }
}

fn queue(ui: &mut egui::Ui, state: &AppState) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        heading(ui, icons::layers(), tr("Queue results", "Kết quả hàng chờ"));
        let count = |v: Verdict| state.files.iter().filter(|f| f.scan.as_ref().is_some_and(|s| s.verdict == v)).count();
        let unscanned = state.files.iter().filter(|f| f.scan.is_none()).count();
        ui.horizontal(|ui| {
            widgets::pill(ui, &format!("{} {}", tr("Clean", "Sạch"), count(Verdict::Clean)), theme::accent_text(), theme::accent_soft());
            widgets::pill(ui, &format!("{} {}", tr("Suspicious", "Đáng ngờ"), count(Verdict::Suspicious)), theme::warning(), theme::surface_alt());
            widgets::pill(ui, &format!("{} {}", tr("Not scanned", "Chưa quét"), unscanned), theme::fg_muted(), theme::surface_alt());
        });
        ui.add_space(8.0);
        let flagged: Vec<_> = state.files.iter().filter(|f| f.scan.as_ref().is_some_and(|s| s.verdict > Verdict::Clean)).collect();
        if flagged.is_empty() {
            ui.label(theme::muted(tr("Nothing suspicious in the queue.", "Không có gì đáng ngờ trong hàng chờ."), 12.0));
        }
        egui::ScrollArea::vertical().id_salt("sec-queue").max_height(220.0).show(ui, |ui| {
            for f in flagged {
                ui.label(theme::bold(&f.name, 13.0).color(theme::warning()));
                if let Some(s) = &f.scan { findings(ui, &s.findings); }
                ui.add_space(4.0);
            }
        });
        ui.label(theme::muted(tr("Suspicious images are still processed: the output is rebuilt from pixels only, so hidden data is dropped.",
            "Ảnh đáng ngờ vẫn được xử lý: đầu ra dựng lại chỉ từ pixel nên dữ liệu ẩn bị loại bỏ."), 11.0));
    });
}

fn entry_row(ui: &mut egui::Ui, e: &quarantine::Entry) -> bool {
    let mut restore = false;
    egui::Frame::new().fill(theme::surface_alt()).stroke(Stroke::new(1.0, theme::border())).corner_radius(10).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 140.0);
                let name = e.original.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                ui.label(theme::bold(name, 13.0).color(theme::danger()));
                ui.label(theme::muted(e.original.parent().map(|p| p.display().to_string()).unwrap_or_default(), 11.0));
                for (en, vi, detail) in &e.reasons {
                    ui.label(RichText::new(format!("• {}  —  {detail}", pick(en, vi))).size(11.0).color(theme::fg_muted()));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                restore = widgets::secondary_button(ui, icons::download(), tr("Restore", "Khôi phục"), egui::vec2(120.0, 32.0), true)
                    .on_hover_text(tr("Only restore files you trust.", "Chỉ khôi phục file bạn tin tưởng.")).clicked();
            });
        });
    });
    restore
}

fn quarantine_card(ui: &mut egui::Ui, state: &mut AppState, list: &mut Vec<quarantine::Entry>) {
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            heading(ui, icons::trash(), &format!("{} ({})", tr("Quarantine", "Khu cách ly"), list.len()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if widgets::secondary_button(ui, icons::folder(), tr("Open folder", "Mở thư mục"), egui::vec2(140.0, 32.0), true).clicked() {
                    let _ = std::fs::create_dir_all(&state.quarantine_dir);
                    os::open(&state.quarantine_dir);
                }
                if widgets::secondary_button(ui, icons::download(), tr("Export CSV", "Xuất CSV"), egui::vec2(130.0, 32.0), true).clicked() {
                    if let Some(to) = rfd::FileDialog::new().set_file_name("pixelforge-scan.csv").add_filter("CSV", &["csv"]).save_file() {
                        let queue: Vec<_> = state.files.iter().map(|f| (f.path.clone(), f.scan.clone())).collect();
                        state.message = match std::fs::write(&to, crate::security::report_csv(&queue, list)) {
                            Ok(()) => format!("{} {}", tr("Report saved:", "Đã lưu báo cáo:"), to.display()),
                            Err(e) => e.to_string(),
                        };
                    }
                }
            });
        });
        if list.is_empty() { ui.label(theme::muted(tr("No quarantined files.", "Chưa có file nào bị cách ly."), 12.0)); }
        let mut done = None;
        for (i, e) in list.iter().enumerate() {
            if entry_row(ui, e) { done = Some(i); }
            ui.add_space(4.0);
        }
        if let Some(i) = done { restore(state, list, i); }
    });
}

fn restore(state: &mut AppState, list: &mut Vec<quarantine::Entry>, i: usize) {
    match state.restore(&list[i]) {
        Ok(()) => { list.remove(i); }
        Err(e) => state.message = e.to_string(),
    }
}

/// Asked right after a scan quarantined something: keep it there, or restore it.
pub fn prompt(ctx: &egui::Context, state: &mut AppState, list: &mut Vec<quarantine::Entry>) {
    if state.quarantine_prompt.is_empty() { return; }
    let frame = egui::Frame::new().fill(theme::surface()).stroke(Stroke::new(1.0, theme::border())).corner_radius(14).inner_margin(20);
    let mut close = false;
    let mut restore_at = None;
    let resp = egui::Modal::new(egui::Id::unique("quarantine-prompt")).frame(frame).show(ctx, |ui| {
        ui.set_width(560.0);
        ui.horizontal(|ui| {
            widgets::icon_tile(ui, icons::shield(), theme::danger(), theme::surface_alt());
            ui.label(theme::bold(tr("Dangerous files quarantined", "Đã cách ly file nguy hiểm"), 17.0));
        });
        ui.label(theme::muted(tr("These files carry signs of malware and were moved to quarantine. Restore any of them?",
            "Các file này có dấu hiệu mã độc và đã được chuyển vào khu cách ly. Bạn có muốn khôi phục file nào không?"), 12.0));
        ui.add_space(8.0);
        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
            for (i, e) in state.quarantine_prompt.iter().enumerate() {
                if entry_row(ui, e) { restore_at = Some(i); }
                ui.add_space(4.0);
            }
        });
        ui.add_space(8.0);
        if widgets::primary_button(ui, icons::shield(), tr("Keep in quarantine", "Giữ trong khu cách ly"), egui::vec2(ui.available_width(), 40.0), true).clicked() { close = true; }
    });
    if let Some(i) = restore_at {
        let e = state.quarantine_prompt.remove(i);
        if let Some(j) = list.iter().position(|x| x.stored == e.stored) { restore(state, list, j); } else if let Err(err) = state.restore(&e) { state.message = err.to_string(); }
    }
    if close || resp.should_close() { state.quarantine_prompt.clear(); }
}
