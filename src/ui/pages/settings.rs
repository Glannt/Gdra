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
    /// Windows 11 Acrylic behind the main window.
    pub acrylic: bool,
    /// Opacity of the colour over the Acrylic, 20–95 % (lower = more glass).
    pub glass_tint: u8,
}

impl General {
    pub fn load(get: impl Fn(&str) -> String) -> Self {
        Self {
            start_minimized: get("start_minimized") == "1",
            notifications: get("notifications") != "0",
            english_suffix: get("english_suffix") == "1",
            history_days: get("history_days").parse().unwrap_or(30).clamp(1, 365),
            acrylic: get("acrylic") != "0",
            glass_tint: get("glass_tint").parse().unwrap_or(55).clamp(20, 95),
        }
    }
    pub fn save(&self, s: &mut dyn eframe::Storage) {
        let flag = |b: bool| if b { "1" } else { "0" }.to_string();
        s.set_string("start_minimized", flag(self.start_minimized));
        s.set_string("notifications", flag(self.notifications));
        s.set_string("english_suffix", flag(self.english_suffix));
        s.set_string("history_days", self.history_days.to_string());
        s.set_string("acrylic", flag(self.acrylic));
        s.set_string("glass_tint", self.glass_tint.to_string());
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
    pub ffmpeg: &'a mut crate::ui::ffmpeg_prompt::FfmpegPrompt,
}

pub fn show(ui: &mut egui::Ui, a: Args) {
    ui.label(theme::bold(tr("Settings", "Cài đặt"), 17.0));
    ui.label(theme::muted(tr("Changes apply at once.", "Thay đổi có hiệu lực ngay."), 13.0));
    ui.add_space(12.0);
    let tabs = [tr("General", "Chung"), tr("Appearance", "Giao diện"), tr("Keys", "Phím tắt"), tr("Wheel", "Vòng thao tác"),
        tr("Files", "Tệp"), tr("Privacy", "Riêng tư"), tr("Advanced", "Nâng cao")];
    widgets::underline_tabs(ui, &tabs, a.tab);
    ui.add_space(12.0);
    widgets::card(ui, |ui| {
        ui.set_width(ui.available_width());
        match *a.tab {
            0 => general(ui, a.general),
            1 => appearance(ui, a.theme_mode, a.lang, a.reduced_motion, a.general),
            2 => keys(ui, a.wheel),
            3 => wheel_page(ui, a.paused, a.wheel),
            4 => files(ui, a.general),
            5 => privacy(ui, a.general, a.jobs),
            _ => advanced(ui, a.ffmpeg, a.jobs.list.iter().any(|j| j.status.active())),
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
    switch(ui, &mut g.notifications, tr("Notifications", "Thông báo"),
        tr("Small card at the bottom right: job results (with Undo and Show), copied paths, saved clipboard, wheel paused. Off: none at all.",
            "Thẻ nhỏ góc phải dưới: kết quả tác vụ (có Hoàn tác và Mở), đã copy đường dẫn, đã lưu clipboard, tạm dừng vòng. Tắt: không hiện thông báo nào."));
    ui.label(theme::muted(tr("The wheel only reacts to drags that start in Explorer or on the desktop.",
        "Vòng thao tác chỉ phản ứng với thao tác kéo bắt đầu trong Explorer hoặc trên Desktop."), 12.0));
}

fn appearance(ui: &mut egui::Ui, mode: &mut Mode, lang: &mut Choice, reduced: &mut bool, g: &mut General) {
    title(ui, tr("Appearance", "Giao diện"));
    row(ui, tr("Theme", "Chủ đề"), |ui| {
        for (m, icon, t) in [(Mode::System, crate::ui::icons::monitor(), tr("System", "Hệ thống")), (Mode::Light, crate::ui::icons::sun(), tr("Light", "Sáng")), (Mode::Dark, crate::ui::icons::moon(), tr("Dark", "Tối"))] {
            if widgets::icon_chip(ui, icon, t, *mode == m).clicked() { *mode = m; }
        }
    });
    row(ui, tr("Language", "Ngôn ngữ"), |ui| {
        egui::ComboBox::from_id_salt("settings-lang").selected_text(lang.label()).width(200.0).show_ui(ui, |ui| {
            for c in [Choice::System, Choice::En, Choice::Vi] { ui.selectable_value(lang, c, c.label()); }
        });
    });
    switch(ui, reduced, tr("Reduce motion", "Giảm hiệu ứng chuyển động"),
        tr("No grow or fade animations on the wheel.", "Bỏ hiệu ứng phóng to và hiện dần của vòng thao tác."));
    switch(ui, &mut g.acrylic, tr("Acrylic background", "Nền kính mờ (Acrylic)"),
        tr("Windows 11 blurs what is behind the window. Turns solid while the window is not active.", "Windows 11 làm mờ phần phía sau cửa sổ. Tự về nền đặc khi cửa sổ không được chọn."));
    if g.acrylic {
        row(ui, tr("Background opacity", "Độ đục nền"), |ui| { ui.add(egui::Slider::new(&mut g.glass_tint, 20..=95).suffix(" %")); });
    }
}

/// Shortcut names (en, vi) and one-line descriptions, in `platform::HOTKEYS` order.
const SHORTCUT_TEXT: [((&str, &str), (&str, &str)); platform::SHORTCUTS] = [
    (("Wheel for selected files", "Vòng cho file đang chọn"),
     ("Opens the wheel for the files selected in Explorer or on the desktop.", "Mở vòng thao tác cho các file đang chọn trong Explorer hoặc Desktop.")),
    (("Save clipboard as a file", "Lưu clipboard thành file"),
     ("The copied image or text becomes a file in the Explorer folder in front.", "Ảnh hoặc chữ đang copy thành file trong thư mục Explorer đang mở.")),
    (("Pause or resume the wheel", "Tạm dừng / bật lại vòng"), ("Same as the tray item.", "Giống mục trên khay.")),
    (("Open Gdra settings", "Mở cài đặt Gdra"), ("Shows this page.", "Mở trang này.")),
];

/// Keys drawn as separate key caps, like PowerToys.
fn key_caps(ui: &mut egui::Ui, combo: (u32, u32), strong: bool) {
    if combo.1 == 0 { ui.label(theme::muted(tr("Off", "Tắt"), 13.0)); return; }
    let mut parts = wheel::hotkey_parts(combo);
    // In a right-to-left row the first key would land rightmost; keep the reading order Ctrl, Alt, key.
    if ui.layout().prefer_right_to_left() { parts.reverse(); }
    let (fill, ink) = if strong { (theme::accent(), theme::on_accent()) } else { (theme::surface_alt(), theme::fg()) };
    for part in &parts {
        egui::Frame::new().fill(fill).corner_radius(6).inner_margin(egui::Margin::symmetric(10, 4))
            .stroke(egui::Stroke::new(1.0, theme::border())).show(ui, |ui| { ui.label(theme::bold(part.as_str(), 12.5).color(ink)); });
    }
}

/// Index of the drag trigger key in `Prefs::editing` (after the global shortcuts).
const TRIGGER: usize = platform::SHORTCUTS;

/// One shortcut per row: name and purpose on the left, key caps and an edit button on the right.
fn keys(ui: &mut egui::Ui, p: &mut wheel::Prefs) {
    title(ui, tr("Keys", "Phím tắt"));
    let rows = std::iter::once((TRIGGER, (("Open the wheel while dragging", "Mở vòng khi đang kéo"),
        ("Keep the mouse button down on a file and press this key; press again to switch mode.", "Giữ chuột trên file đang kéo rồi nhấn phím này; nhấn tiếp để đổi chế độ."))))
        .chain(SHORTCUT_TEXT.into_iter().enumerate());
    for (slot, ((name, name_vi), (hint, hint_vi))) in rows {
        shortcut_row(ui, crate::ui::i18n::pick(name, name_vi), crate::ui::i18n::pick(hint, hint_vi), |ui| {
            if widgets::ghost_icon(ui, crate::ui::icons::edit(), tr("Edit shortcut", "Sửa phím tắt")).clicked() {
                p.editing = Some((slot, None));
                platform::record(if slot == TRIGGER { 2 } else { 1 });
            }
            key_caps(ui, if slot == TRIGGER { (0, p.trigger) } else { p.keys[slot] }, false);
        });
    }
    edit_dialog(ui, p);
}

fn shortcut_row(ui: &mut egui::Ui, name: &str, hint: &str, right: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 340.0).max(220.0));
            ui.label(theme::bold(name, 13.0));
            ui.add(egui::Label::new(theme::muted(hint, 12.0)).wrap());
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(4.0);
}

/// "Activation shortcut" dialog: press a combination (or one key for the drag trigger), see it as key caps,
/// then Save / Reset / Turn off / Cancel. Keys come from the keyboard hook, so Win and taken combinations work.
fn edit_dialog(ui: &mut egui::Ui, p: &mut wheel::Prefs) {
    let Some((slot, draft)) = p.editing else { return };
    let single = slot == TRIGGER;
    // Fallback when the hook is not running (debug demo runs): keys egui sees in this window.
    let typed = ui.input(|i| i.events.iter().find_map(|e| match e {
        egui::Event::Key { key, pressed: true, modifiers, .. } if *key != egui::Key::Escape =>
            wheel::vk_of(*key).map(|vk| ((modifiers.alt as u32) | (modifiers.ctrl as u32) << 1 | (modifiers.shift as u32) << 2, vk)),
        _ => None,
    }));
    let draft = platform::take_recorded().or(typed).map(|(m, vk)| if single { (0, vk) } else { (m, vk) }).or(draft);
    let current = if single { (0, p.trigger) } else { p.keys[slot] };
    let problem = draft.and_then(|d| if single { None } else { wheel::shortcut_problem(&p.keys, slot, d) });
    let mut close = None; // Some(new value) or Some(None) for cancel
    let modal = egui::Modal::new(egui::Id::unique("shortcut-edit")).frame(egui::Frame::new().fill(theme::surface()).corner_radius(10).inner_margin(18)
        .stroke(egui::Stroke::new(1.0, theme::border())));
    let resp = modal.show(ui.ctx(), |ui| {
        ui.set_width(400.0);
        ui.label(theme::bold(if single { tr("Trigger key", "Phím kích hoạt") } else { tr("Activation shortcut", "Phím tắt kích hoạt") }, 16.0));
        ui.label(theme::muted(if single { tr("Press the key to use while dragging.", "Nhấn phím muốn dùng khi đang kéo.") }
            else { tr("Press the combination you want. It needs Ctrl, Alt or Win.", "Nhấn tổ hợp bạn muốn. Cần có Ctrl, Alt hoặc Win.") }, 12.5));
        ui.add_space(10.0);
        // Fixed-height well: the caps never stretch with the dialog.
        let (well, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 56.0), egui::Sense::hover());
        ui.painter().rect_filled(well, 8, theme::bg());
        let shown = draft.unwrap_or(current);
        ui.scope_builder(egui::UiBuilder::new().max_rect(well.shrink(12.0)).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            key_caps(ui, shown, draft.is_some() && problem.is_none());
        });
        if let Some((en, vi)) = problem { ui.add_space(6.0); ui.label(egui::RichText::new(crate::ui::i18n::pick(en, vi)).color(theme::danger()).size(12.5)); }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let ok = draft.is_some() && problem.is_none();
            if widgets::primary_button(ui, crate::ui::icons::zap(), tr("Save", "Lưu"), egui::vec2(84.0, 30.0), ok).clicked() { close = Some(draft); }
            if widgets::secondary_button(ui, crate::ui::icons::convert(), tr("Reset", "Mặc định"), egui::vec2(100.0, 30.0), true).clicked() {
                close = Some(Some(if single { (0, 0x10) } else { wheel::DEFAULT_KEYS[slot] }));
            }
            if !single && widgets::secondary_button(ui, crate::ui::icons::close(), tr("Turn off", "Tắt"), egui::vec2(84.0, 30.0), true).clicked() { close = Some(Some((0, 0))); }
            if widgets::secondary_button(ui, crate::ui::icons::close(), tr("Cancel", "Huỷ"), egui::vec2(84.0, 30.0), true).clicked() { close = Some(None); }
        });
    });
    if resp.should_close() && close.is_none() { close = Some(None); }
    match close {
        Some(value) => {
            platform::record(0);
            match value { Some(v) if single => p.trigger = v.1, Some(v) => p.keys[slot] = v, None => {} }
            p.editing = None;
            p.apply();
        }
        None => { p.editing = Some((slot, draft)); ui.ctx().request_repaint_after(std::time::Duration::from_millis(50)); }
    }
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
    row(ui, tr("Seasonal look", "Chủ đề mùa"), |ui| {
        for (v, (en, vi)) in crate::ui::season::CHOICES {
            if widgets::chip(ui, crate::ui::i18n::pick(en, vi), p.season == v).clicked() { p.season = v; p.apply(); }
        }
    });
    ui.label(theme::muted(tr("Auto follows the month on this PC: Jan–Mar spring, Apr–Jun summer, Jul–Sep autumn, Oct–Dec winter (turned round for a southern-hemisphere region).",
        "Tự động theo tháng trên máy: tháng 1–3 xuân, 4–6 hạ, 7–9 thu, 10–12 đông (đảo lại nếu vùng trong Windows ở Nam bán cầu)."), 12.0));
    ui.add_space(6.0);
    wheel_items(ui);
}

/// S14: choose which operations each ring shows. Hidden ones stay available elsewhere (Workspace tabs).
fn wheel_items(ui: &mut egui::Ui) {
    use crate::domain::registry::{self, Mode};
    ui.label(theme::bold(tr("Items on the wheel", "Mục trên vòng"), 13.0));
    ui.label(theme::muted(tr("Untick what you never use; drag the handle to change the order on the ring.", "Bỏ chọn mục không dùng; kéo tay cầm để đổi thứ tự trên vòng."), 12.0));
    ui.add_space(6.0);
    let mut hidden = wheel::HIDDEN.lock().map(|h| h.clone()).unwrap_or_default();
    let before = hidden.len();
    let mut moved: Option<(Mode, usize, usize)> = None; // (ring, from, insert before)
    ui.columns(3, |cols| {
        for (col, mode) in cols.iter_mut().zip([Mode::Convert, Mode::Tools, Mode::Actions]) {
            col.label(theme::bold(crate::ui::i18n::pick(mode.label().0, mode.label().1), 13.0).color(theme::accent_text()));
            let list = wheel::ordered(registry::all().into_iter().filter(|d| d.mode == mode).collect());
            for (i, d) in list.iter().enumerate() {
                let name = match d.group { Some(g) => format!("{} › {}", crate::ui::i18n::pick(g.0, g.1), crate::ui::i18n::pick(d.label.0, d.label.1)), None => crate::ui::i18n::pick(d.label.0, d.label.1).to_string() };
                let row = col.horizontal(|ui| {
                    ui.dnd_drag_source(egui::Id::unique(("wheel-order", mode as u8, d.id)), (mode as u8, i), |ui| {
                        widgets::icon(ui, crate::ui::icons::grip(), 14.0, theme::fg_muted());
                    }).response.on_hover_cursor(egui::CursorIcon::Grab);
                    let mut on = !hidden.iter().any(|h| h == d.id);
                    if ui.checkbox(&mut on, name).changed() { if on { hidden.retain(|h| h != d.id); } else { hidden.push(d.id.to_string()); } }
                }).response;
                // Drop on the upper or lower half of a row: the dragged item goes above or below it. A line shows where.
                let below = col.ctx().pointer_interact_pos().is_some_and(|p| p.y > row.rect.center().y);
                if row.dnd_hover_payload::<(u8, usize)>().is_some_and(|p| p.0 == mode as u8) {
                    let y = if below { row.rect.bottom() + 1.0 } else { row.rect.top() - 1.0 };
                    col.painter().hline(row.rect.x_range(), y, egui::Stroke::new(2.0, theme::accent()));
                }
                if let Some(p) = row.dnd_release_payload::<(u8, usize)>() && p.0 == mode as u8 { moved = Some((mode, p.1, i + below as usize)); }
            }
        }
    });
    let mut changed = hidden.len() != before;
    ui.add_space(6.0);
    if !hidden.is_empty() && widgets::secondary_button(ui, crate::ui::icons::convert(), tr("Show all", "Hiện tất cả"), egui::vec2(140.0, 30.0), true).clicked() { hidden.clear(); changed = true; }
    if changed { if let Ok(mut h) = wheel::HIDDEN.lock() { *h = hidden; } }
    if let Some((mode, from, to)) = moved {
        // Store the whole order: every ring as shown, with the moved item at its new place.
        let order: Vec<String> = [Mode::Convert, Mode::Tools, Mode::Actions].into_iter().flat_map(|m| {
            let mut ids: Vec<&str> = wheel::ordered(registry::all().into_iter().filter(|d| d.mode == m).collect()).iter().map(|d| d.id).collect();
            if m == mode && from < ids.len() {
                let id = ids.remove(from);
                ids.insert(if to > from { to - 1 } else { to }.min(ids.len()), id);
            }
            ids.into_iter().map(String::from).collect::<Vec<_>>()
        }).collect();
        if let Ok(mut o) = wheel::ORDER.lock() { *o = order; }
    }
    if !wheel::ORDER.lock().map(|o| o.is_empty()).unwrap_or(true)
        && widgets::secondary_button(ui, crate::ui::icons::convert(), tr("Default order", "Thứ tự mặc định"), egui::vec2(150.0, 30.0), true).clicked() {
        if let Ok(mut o) = wheel::ORDER.lock() { o.clear(); }
    }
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
    ui.label(theme::muted(tr("Everything runs on this PC. Gdra sends no data; its only network request is the FFmpeg download you start.",
        "Mọi xử lý chạy trên máy này. Gdra không gửi dữ liệu đi đâu; kết nối mạng duy nhất là tải FFmpeg khi bạn bấm tải."), 13.0));
    ui.add_space(10.0);
    row(ui, tr("Keep job history for", "Giữ lịch sử tác vụ"), |ui| {
        ui.add(egui::Slider::new(&mut g.history_days, 1..=365).suffix(tr(" days", " ngày")));
    });
    if widgets::secondary_button(ui, crate::ui::icons::trash(), tr("Clear job history", "Xoá lịch sử tác vụ"), egui::vec2(200.0, 32.0), true).clicked() {
        jobs.clear_history();
    }
}

fn advanced(ui: &mut egui::Ui, ffmpeg: &mut crate::ui::ffmpeg_prompt::FfmpegPrompt, jobs_running: bool) {
    media(ui, ffmpeg, jobs_running);
    ui.add_space(14.0);
    title(ui, tr("Advanced", "Nâng cao"));
    let dir = crate::security::data_dir();
    row(ui, tr("Data folder", "Thư mục dữ liệu"), |ui| {
        ui.label(theme::muted(dir.display().to_string().as_str(), 12.0));
    });
    if widgets::secondary_button(ui, crate::ui::icons::folder(), tr("Open data folder", "Mở thư mục dữ liệu"), egui::vec2(200.0, 32.0), true).clicked() {
        let _ = std::fs::create_dir_all(&dir);
        crate::utils::os::open(&dir);
    }
    if widgets::secondary_button(ui, crate::ui::icons::info(), tr("Third-party licences", "Giấy phép bên thứ ba"), egui::vec2(200.0, 32.0), true).clicked() {
        open_licences();
    }
    ui.add_space(8.0);
    ui.label(theme::muted(concat!("Gdra v", env!("CARGO_PKG_VERSION")), 12.0));
}

/// FFmpeg for audio: where it comes from, download / remove, its licence and source (ROADMAP decision C).
/// `jobs_running`: a job may be running Gdra's copy, so Remove waits for it.
fn media(ui: &mut egui::Ui, prompt: &mut crate::ui::ffmpeg_prompt::FfmpegPrompt, jobs_running: bool) {
    use crate::media::{ffmpeg::{self, Source}, install::{self, BUILD}};
    title(ui, tr("Media", "Đa phương tiện"));
    let tools = ffmpeg::cached();
    let status = match &tools {
        Some(t) if t.source == Source::Gdra => format!("FFmpeg {} ({})", BUILD.version, tr("downloaded by Gdra", "do Gdra tải về")),
        Some(t) => format!("FFmpeg ({}: {})", tr("from PATH", "từ PATH"), t.ffmpeg.parent().map(|d| d.display().to_string()).unwrap_or_default()),
        None => tr("Not installed", "Chưa cài").into(),
    };
    // A long PATH dir is cut with … to stay inside the card; egui shows the whole text on hover.
    row(ui, "FFmpeg", |ui| { ui.add(egui::Label::new(theme::muted(status, 13.0)).truncate()); });
    prompt.progress_ui(ui);
    if let Some(e) = &prompt.error { ui.colored_label(theme::danger(), e); }
    let own = tools.as_ref().is_some_and(|t| t.source == Source::Gdra);
    // An ffmpeg on PATH is not Gdra's: its licence and where it came from are unknown here, so neither is shown.
    let from_path = tools.is_some() && !own;
    let licence = ffmpeg::own_dir().join("LICENSE.txt");
    // From PATH with no download running, the row would be empty: skip it rather than leave a gap.
    if !from_path || prompt.busy() { ui.horizontal(|ui| {
        if prompt.busy() {
            if widgets::secondary_button(ui, crate::ui::icons::close(), tr("Cancel download", "Huỷ tải"), egui::vec2(170.0, 32.0), true).clicked() { prompt.cancel(); }
        } else if tools.is_none() && widgets::primary_button(ui, crate::ui::icons::download(), tr("Download", "Tải về"), egui::vec2(140.0, 32.0), true).clicked() {
            // Only when nothing works: an ffmpeg on PATH is used as is (README "Audio and FFmpeg").
            prompt.download();
        }
        if own && widgets::secondary_button(ui, crate::ui::icons::trash(), tr("Remove downloaded copy", "Xoá bản đã tải"), egui::vec2(210.0, 32.0), !prompt.busy() && !jobs_running)
            .on_disabled_hover_text(tr("Wait until the running jobs finish.", "Chờ các tác vụ đang chạy xong."))
            .clicked() {
            // Can still fail if another program holds the exe; the error says so.
            prompt.error = install::remove().err().map(|e| format!("{}: {e}", tr("Not removed", "Không xoá được")));
        }
        if !from_path && widgets::secondary_button(ui, crate::ui::icons::info(), tr("Licence", "Giấy phép"), egui::vec2(120.0, 32.0), licence.is_file())
            .on_disabled_hover_text(tr("Available once Gdra has downloaded FFmpeg.", "Có sau khi Gdra tải FFmpeg về."))
            .clicked() {
            crate::utils::os::open(&licence);
        }
    }); }
    if !from_path { ui.horizontal(|ui| {
        ui.label(theme::muted(format!("{} FFmpeg {}, {}. {}:", tr("Gdra downloads", "Gdra tải"), BUILD.version, BUILD.licence, tr("Source", "Nguồn tải")), 12.0));
        ui.hyperlink(BUILD.source);
    }); }
}

/// The notices built into the exe (build.rs), written to a temp file and opened in the text editor.
fn open_licences() {
    static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/licenses.deflate"));
    let Ok(text) = miniz_oxide::inflate::decompress_to_vec(PACKED) else { return };
    let path = std::env::temp_dir().join("Gdra-THIRD-PARTY-LICENSES.txt");
    if std::fs::write(&path, text).is_ok() { crate::utils::os::open(&path); }
}

#[cfg(test)]
mod licence_tests {
    #[test]
    fn licences_are_built_in() {
        static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/licenses.deflate"));
        let text = String::from_utf8(miniz_oxide::inflate::decompress_to_vec(PACKED).unwrap()).unwrap();
        assert!(text.contains("libwebp-sys") && text.contains("rav1e") && text.contains("Permission is hereby granted"));
    }
}
