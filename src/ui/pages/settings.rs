//! Settings & Preferences (SPEC S15): General, Appearance, Keys, Wheel, File handling, Privacy, Advanced.
//! Every change applies at once and is saved with the window state.
use crate::{domain::jobs::Jobs, platform, ui::{i18n::{tr, Choice}, theme::{self, Mode}, wheel, widgets}};
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};

/// Preferences that are not about the wheel itself.
pub struct General {
    pub start_minimized: bool,
    /// Result toast after each wheel job.
    pub notifications: bool,
    /// Tool outputs named "-rotated" etc. even when the UI is in another language.
    pub english_suffix: bool,
    pub history_days: u32,
}

impl General {
    pub fn load(get: impl Fn(&str) -> String) -> Self {
        Self {
            start_minimized: get("start_minimized") == "1",
            notifications: get("notifications") != "0",
            english_suffix: get("english_suffix") == "1",
            history_days: get("history_days").parse().unwrap_or(30).clamp(1, 365),
        }
    }
    pub fn save(&self, s: &mut dyn eframe::Storage) {
        let flag = |b: bool| if b { "1" } else { "0" }.to_string();
        s.set_string("start_minimized", flag(self.start_minimized));
        s.set_string("notifications", flag(self.notifications));
        s.set_string("english_suffix", flag(self.english_suffix));
        s.set_string("history_days", self.history_days.to_string());
    }
}

pub struct Args<'a> {
    pub tab: &'a mut usize,
    pub general: &'a mut General,
    pub theme_mode: &'a mut Mode,
    pub lang: &'a mut Choice,
    pub reduced_motion: &'a mut bool,
    pub paused: &'a AtomicBool,
    pub wheel: &'a mut wheel::Prefs,
    pub jobs: &'a mut Jobs,
}

pub fn show(ui: &mut egui::Ui, a: Args) {
    ui.label(theme::bold(tr("Settings", "Cài đặt"), 22.0));
    ui.label(theme::muted(tr("Changes apply at once.", "Thay đổi có hiệu lực ngay."), 13.0));
    ui.add_space(12.0);
    let tabs = [tr("General", "Chung"), tr("Appearance", "Giao diện"), tr("Keys", "Phím tắt"), tr("Wheel", "Vòng thao tác"),
        tr("Files", "Tệp"), tr("Privacy", "Riêng tư"), tr("Advanced", "Nâng cao")];
    ui.horizontal_wrapped(|ui| {
        for (i, t) in tabs.iter().enumerate() { if widgets::chip(ui, t, *a.tab == i).clicked() { *a.tab = i; } }
    });
    ui.add_space(12.0);
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        match *a.tab {
            0 => general(ui, a.general),
            1 => appearance(ui, a.theme_mode, a.lang, a.reduced_motion),
            2 => keys(ui, a.wheel),
            3 => wheel_page(ui, a.paused, a.wheel),
            4 => files(ui, a.general),
            5 => privacy(ui, a.general, a.jobs),
            _ => advanced(ui),
        }
    });
}

fn title(ui: &mut egui::Ui, t: &str) { ui.label(theme::bold(t, 15.0)); ui.add_space(6.0); }

/// Toggle with a title and one line of explanation. Returns true when flipped.
fn switch(ui: &mut egui::Ui, on: &mut bool, title: &str, hint: &str) -> bool {
    let changed = ui.horizontal(|ui| {
        let c = widgets::toggle(ui, on).changed();
        ui.vertical(|ui| { ui.label(theme::bold(title, 13.0)); ui.label(theme::muted(hint, 12.0)); });
        c
    }).inner;
    ui.add_space(8.0);
    changed
}

fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(260.0, 28.0), egui::Layout::left_to_right(egui::Align::Center), |ui| { ui.set_min_width(260.0); ui.label(theme::bold(label, 13.0)); });
        add(ui);
    });
    ui.add_space(8.0);
}

fn general(ui: &mut egui::Ui, g: &mut General) {
    title(ui, tr("General", "Chung"));
    let mut auto = platform::autostart();
    if switch(ui, &mut auto, tr("Start with Windows", "Khởi động cùng Windows"),
        tr("Runs in the tray after sign-in, window hidden.", "Chạy ở khay sau khi đăng nhập, không mở cửa sổ.")) {
        platform::set_autostart(auto);
    }
    switch(ui, &mut g.start_minimized, tr("Start minimized to the tray", "Mở app thì ẩn xuống khay"),
        tr("The window stays hidden until you open it from the tray.", "Cửa sổ ẩn cho tới khi bạn mở từ khay."));
    switch(ui, &mut g.notifications, tr("Notify when a job finishes", "Báo khi tác vụ xong"),
        tr("Small card at the bottom right with Undo and Show.", "Thẻ nhỏ góc phải dưới có Hoàn tác và Mở."));
    ui.label(theme::muted(tr("The wheel only reacts to drags that start in Explorer or on the desktop.",
        "Vòng thao tác chỉ phản ứng với thao tác kéo bắt đầu trong Explorer hoặc trên Desktop."), 12.0));
}

fn appearance(ui: &mut egui::Ui, mode: &mut Mode, lang: &mut Choice, reduced: &mut bool) {
    title(ui, tr("Appearance", "Giao diện"));
    row(ui, tr("Theme", "Chủ đề"), |ui| {
        for (m, t) in [(Mode::System, tr("System", "Hệ thống")), (Mode::Light, tr("Light", "Sáng")), (Mode::Dark, tr("Dark", "Tối"))] {
            if widgets::chip(ui, t, *mode == m).clicked() { *mode = m; }
        }
    });
    row(ui, tr("Language", "Ngôn ngữ"), |ui| {
        egui::ComboBox::from_id_salt("settings-lang").selected_text(lang.label()).width(200.0).show_ui(ui, |ui| {
            for c in [Choice::System, Choice::En, Choice::Vi] { ui.selectable_value(lang, c, c.label()); }
        });
    });
    switch(ui, reduced, tr("Reduce motion", "Giảm hiệu ứng chuyển động"),
        tr("No grow or fade animations on the wheel.", "Bỏ hiệu ứng phóng to và hiện dần của vòng thao tác."));
}

fn keys(ui: &mut egui::Ui, p: &mut wheel::Prefs) {
    use wheel::{hotkey_label, vk_of};
    title(ui, tr("Keys", "Phím tắt"));
    row(ui, tr("Open the wheel while dragging", "Mở vòng khi đang kéo"), |ui| { ui.label(theme::muted("Shift", 13.0)); });
    row(ui, tr("Open the wheel for selected files", "Mở vòng cho file đang chọn"), |ui| {
        let text = if p.recording { tr("Press keys… (Esc cancels)", "Nhấn tổ hợp phím… (Esc để huỷ)").to_string() } else { hotkey_label(p.hotkey) };
        let b = egui::Button::new(theme::bold(text.as_str(), 13.0)).min_size(egui::vec2(200.0, 30.0))
            .stroke(egui::Stroke::new(1.0, if p.recording { theme::accent() } else { theme::border() }));
        if ui.add(b).clicked() { p.recording = !p.recording; }
        if !platform::HOTKEY_OK.load(Ordering::Relaxed) {
            ui.label(egui::RichText::new(tr("Taken by another app", "Ứng dụng khác đang dùng")).color(theme::danger()).size(12.0));
        }
    });
    ui.label(theme::muted(tr("Use Ctrl or Alt with a letter, digit, F1–F12 or Space.", "Dùng Ctrl hoặc Alt cùng chữ, số, F1–F12 hoặc Space."), 12.0));
    if !p.recording { return; }
    let pressed = ui.input(|i| i.events.iter().find_map(|e| match e {
        egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
        _ => None,
    }));
    match pressed {
        Some((egui::Key::Escape, _)) => p.recording = false,
        // Ctrl or Alt is required so the shortcut never steals normal typing.
        Some((key, m)) if (m.ctrl || m.alt) && vk_of(key).is_some() => {
            p.hotkey = ((m.alt as u32) | (m.ctrl as u32) << 1 | (m.shift as u32) << 2, vk_of(key).unwrap_or(0x20));
            p.recording = false;
            p.apply();
        }
        _ => {}
    }
    ui.ctx().request_repaint();
}

fn wheel_page(ui: &mut egui::Ui, paused: &AtomicBool, p: &mut wheel::Prefs) {
    title(ui, tr("Wheel", "Vòng thao tác"));
    let mut on = !paused.load(Ordering::Relaxed);
    if switch(ui, &mut on, tr("Wheel on", "Bật vòng thao tác"),
        tr("Off: Shift and the shortcut do nothing until you turn it back on.", "Tắt: Shift và phím tắt không làm gì cho tới khi bật lại.")) {
        paused.store(!on, Ordering::Relaxed);
    }
    row(ui, tr("Hover delay before a group opens", "Giữ chuột bao lâu thì mở nhóm"), |ui| {
        if ui.add(egui::Slider::new(&mut p.dwell_ms, 200..=2000).step_by(50.0).suffix(" ms")).changed() { p.apply(); }
    });
}

fn files(ui: &mut egui::Ui, g: &mut General) {
    title(ui, tr("File handling", "Xử lý tệp"));
    row(ui, tr("Output location", "Nơi lưu kết quả"), |ui| { ui.label(theme::muted(tr("Next to the original", "Cạnh file gốc"), 13.0)); });
    row(ui, tr("Name already taken", "Trùng tên"), |ui| { ui.label(theme::muted(tr("Add (2), (3)… — never overwrite", "Thêm (2), (3)… — không bao giờ ghi đè"), 13.0)); });
    switch(ui, &mut g.english_suffix, tr("English name suffixes", "Hậu tố tên bằng tiếng Anh"),
        tr("photo-rotated.png instead of the UI language (photo-xoay.png).", "photo-rotated.png thay vì theo ngôn ngữ giao diện (photo-xoay.png)."));
}

fn privacy(ui: &mut egui::Ui, g: &mut General, jobs: &mut Jobs) {
    title(ui, tr("Privacy", "Riêng tư"));
    ui.label(theme::muted(tr("Everything runs on this PC. Gdra makes no network requests and sends no data.",
        "Mọi xử lý chạy trên máy này. Gdra không kết nối mạng và không gửi dữ liệu đi đâu."), 13.0));
    ui.add_space(10.0);
    row(ui, tr("Keep job history for", "Giữ lịch sử tác vụ"), |ui| {
        ui.add(egui::Slider::new(&mut g.history_days, 1..=365).suffix(tr(" days", " ngày")));
    });
    if widgets::secondary_button(ui, crate::ui::icons::trash(), tr("Clear job history", "Xoá lịch sử tác vụ"), egui::vec2(200.0, 32.0), true).clicked() {
        jobs.clear_history();
    }
}

fn advanced(ui: &mut egui::Ui) {
    title(ui, tr("Advanced", "Nâng cao"));
    let dir = crate::security::data_dir();
    row(ui, tr("Data folder", "Thư mục dữ liệu"), |ui| {
        ui.label(theme::muted(dir.display().to_string().as_str(), 12.0));
    });
    if widgets::secondary_button(ui, crate::ui::icons::folder(), tr("Open data folder", "Mở thư mục dữ liệu"), egui::vec2(200.0, 32.0), true).clicked() {
        let _ = std::fs::create_dir_all(&dir);
        crate::utils::os::open(&dir);
    }
    ui.add_space(8.0);
    ui.label(theme::muted(concat!("Gdra v", env!("CARGO_PKG_VERSION")), 12.0));
}
