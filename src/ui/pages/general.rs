//! General: start, look, the shortcut to this window, and what Gdra is.
use super::{button_row, flag_row, shortcut_row};
use crate::{app::{App, Command}, ui::{core::{Id, Ui}, widgets::*}, win::keys::Shortcut};

const ID: Id = Id::new("general");
const CHOICE: f32 = 176.0;

pub fn ui(ui: &mut Ui, app: &mut App) {
    startup(ui, app);
    appearance(ui, app);
    let l = ui.lang;
    heading(ui, l.tr("Shortcut", "Phím tắt"), false);
    ui.card(ID.at(20), &mut |ui| shortcut_row(ui, ID.at(21), &Row { icon: Some('\u{E765}'), name: l.tr("Open Gdra", "Mở Gdra"), ..Row::default() }, app, Shortcut::Open));
    about(ui, app);
}

fn startup(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    heading(ui, l.tr("Startup", "Khởi động"), false);
    ui.card(ID.at(0), &mut |ui| {
        let on = app.windows.starts_gdra;
        let row = Row { icon: Some('\u{E7E8}'), name: l.tr("Start with Windows", "Khởi động cùng Windows"),
            help: l.tr("Gdra waits in the tray after you sign in.", "Gdra chờ sẵn ở khay hệ thống sau khi bạn đăng nhập."), ..Row::default() };
        if flag_row(ui, ID.at(1), &row, on) { app.later(Command::StartWithWindows(!on)); }
        let on = app.store.settings().flag("start_minimized");
        let row = Row { name: l.tr("Start in the tray", "Mở ẩn ở khay hệ thống"), help: l.tr("Opening Gdra shows no window.", "Mở Gdra mà không hiện cửa sổ."), ..Row::default() };
        if flag_row(ui, ID.at(2), &row, on) { app.set_flag("start_minimized", !on); }
        let on = app.store.settings().flag("notifications");
        let row = Row { icon: Some('\u{EA8F}'), name: l.tr("Notices", "Thông báo"), help: l.tr("A small card after each job, with Undo.", "Thẻ nhỏ sau mỗi việc, có nút Hoàn tác."), ..Row::default() };
        if flag_row(ui, ID.at(3), &row, on) { app.set_flag("notifications", !on); }
    });
}

fn appearance(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let system = l.tr("Same as Windows", "Theo Windows");
    heading(ui, l.tr("Appearance", "Giao diện"), false);
    ui.card(ID.at(10), &mut |ui| {
        let (light, dark) = (l.tr("Light", "Sáng"), l.tr("Dark", "Tối"));
        choice_row(ui, app, ID.at(11), '\u{E793}', l.tr("Theme", "Chủ đề"), "theme_mode", &[("system", system), ("light", light), ("dark", dark)]);
        choice_row(ui, app, ID.at(12), '\u{F2B7}', l.tr("Language", "Ngôn ngữ"), "lang", &[("system", system), ("en", "English"), ("vi", "Tiếng Việt")]);
        let (allowed, on) = (app.windows.transparency, app.store.settings().flag("transparency"));
        let help = if allowed { l.tr("Lets the desktop colour show through.", "Để màu nền desktop hiện nhẹ qua cửa sổ.") } else { l.tr("Turned off in Windows settings.", "Đang tắt trong cài đặt Windows.") };
        let row = Row { icon: Some('\u{EF1F}'), name: l.tr("Transparency effects", "Hiệu ứng trong suốt"), help, ..Row::default() };
        ui.enabled(allowed, &mut |ui| if flag_row(ui, ID.at(13), &row, on && allowed) { app.set_look("transparency", if on { "0" } else { "1" }); });
    });
}

/// `items`: saved value and text.
fn choice_row(ui: &mut Ui, app: &mut App, id: Id, icon: char, name: &str, setting: &str, items: &[(&str, &str)]) {
    let now = items.iter().position(|i| i.0 == app.store.settings().get(setting)).unwrap_or(0);
    let texts: Vec<&str> = items.iter().map(|i| i.1).collect();
    setting_row(ui, id, &Row { icon: Some(icon), name, ..Row::default() }, CHOICE, &mut |ui, r| {
        if let Some(i) = drop_down(ui, id.at(0), r, name, &texts, now) { app.set_look(setting, items[i].0); }
    });
}

fn about(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let open = l.tr("Open", "Mở");
    heading(ui, l.tr("About", "Giới thiệu"), false);
    ui.card(ID.at(30), &mut |ui| {
        let row = Row { icon: Some('\u{E946}'), name: concat!("Gdra ", env!("CARGO_PKG_VERSION")),
            help: l.tr("Works on this PC only and sends nothing. It goes online only to download FFmpeg.", "Chỉ chạy trên máy này, không gửi dữ liệu. Chỉ lên mạng khi bạn tải FFmpeg."), ..Row::default() };
        // shortcut: disabled until step 9 of the build order brings the guide.
        button_row(ui, ID.at(31), &row, l.tr("How to use", "Cách dùng"), false);
        let folder = app.dir.display().to_string();
        let row = Row { icon: Some('\u{E8B7}'), name: l.tr("Data folder", "Thư mục dữ liệu"), help: &folder, ..Row::default() };
        if button_row(ui, ID.at(32), &row, open, true) { app.later(Command::Open(app.dir.clone())); }
        let row = Row { icon: Some('\u{E8A5}'), name: l.tr("Third-party licences", "Giấy phép bên thứ ba"), ..Row::default() };
        if button_row(ui, ID.at(33), &row, open, true) { app.later(Command::Licences); }
    });
}
