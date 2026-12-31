//! Questions in a small window of their own: a confirmation, and the recording of a shortcut.
use super::{canvas::Rect, core::{Id, Key, Ui}, i18n::Lang, pages::scan, text::{Align, Overflow, Style}, widgets::*, window::{Kind, Spec, View}};
use crate::{app::{Act, App, Command}, domain::{context::FileContext, preset::Preset, settings::{Settings, Window}}, security::quarantine::Entry, win::keys::{self, Combo, Problem, Shortcut}};
use std::path::{Path, PathBuf};

pub const WIDTH: f32 = 440.0;
/// The same with a list in it.
pub const WIDE: f32 = 560.0;
pub const PAD: f32 = 24.0;
const ID: Id = Id::new("dialog");

pub fn spec(key: &'static str) -> Spec { Spec { key, kind: Kind::Dialog, size: (WIDTH, 200.0), min: (WIDTH, 0.0), saved: None } }

/// A button; `main` is the one Enter presses.
pub struct Choice<'a> { pub text: &'a str, pub main: bool, pub on: bool }

/// Title, text, `content`, and the buttons at the bottom right. The answer is the button that was used.
pub fn frame(ui: &mut Ui, title: &str, text: &str, buttons: &[Choice], content: &mut dyn FnMut(&mut Ui)) -> Option<usize> {
    let t = ui.theme;
    ui.space(12.0);
    let used = ui.within(ui.area.inset(PAD, 0.0), &mut |ui| {
        paragraph(ui, title, Style::Title, t.text);
        ui.space(8.0);
        if !text.is_empty() { paragraph(ui, text, Style::Body, t.text2); }
        content(ui);
    });
    ui.space(used + 20.0);
    let foot = ui.row(64.0);
    ui.divider(foot);
    let widths: Vec<f32> = buttons.iter().map(|b| button_width(ui, b.text, None)).collect();
    let mut rest = foot.cut_right(PAD).at_right(widths.iter().sum::<f32>() + 8.0 * (widths.len() - 1) as f32, 32.0);
    let mut used = None;
    for (i, b) in buttons.iter().enumerate() {
        ui.enabled(b.on, &mut |ui| if button(ui, ID.at(i), rest.at_left(widths[i], 32.0), b.text, None, if b.main { Look::Accent } else { Look::Normal }) { used = Some(i); });
        rest = rest.cut_left(widths[i] + 8.0);
    }
    // Enter without a focused button is for the main one.
    used.or_else(|| buttons.iter().position(|b| b.main && b.on).filter(|_| ui.take_key(Key::Enter)))
}

/// A question before something that cannot be taken back easily. Esc answers it the safe way: nothing happens.
pub enum Confirm {
    Move { files: FileContext, to: PathBuf },
    /// Title of the job, its finished and all files.
    Stop { job: String, done: usize, all: usize },
    ClearHistory,
    /// A file leaves the quarantine: back to its folder, or deleted for good.
    TakeOut { stored: PathBuf, name: String, delete: bool },
}

impl Confirm {
    pub const KEY: &str = "confirm";
    pub fn spec() -> Spec { spec(Self::KEY) }
}

impl View for Confirm {
    fn title(&self, _: Lang) -> String { "Gdra".into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let l = ui.lang;
        let cancel = l.tr("Cancel", "Hủy");
        let (title, text, [yes, no], safe_first, act) = match self {
            Self::Move { files, to } => {
                let n = files.items.len();
                let from = files.items[0].path.parent().unwrap_or(Path::new("")).display();
                (format!("{} {n} {}?", l.tr("Move", "Di chuyển"), l.tr(if n == 1 { "file" } else { "files" }, "tệp")),
                    match (l, n) {
                        (Lang::Vi, _) => format!("Các tệp rời {from} và chuyển tới {}. Bạn có thể hoàn tác.", to.display()),
                        (_, 1) => format!("It leaves {from} and goes to {}. You can undo this.", to.display()),
                        _ => format!("They leave {from} and go to {}. You can undo this.", to.display()),
                    },
                    [l.tr("Move", "Di chuyển"), cancel], false, Act::Move { files: files.clone(), to: to.clone() })
            }
            Self::Stop { job, done, all } => (l.tr("Stop the running job?", "Dừng việc đang chạy?").into(),
                format!("{job} {} {}. {}", l.tr("is at", "đang ở"), super::notice::part(*done, *all, l), l.tr("Finished files stay.", "Các tệp đã xong vẫn còn.")),
                [l.tr("Stop and exit", "Dừng và thoát"), l.tr("Keep running", "Chạy tiếp")], true, Act::StopAndExit),
            Self::ClearHistory => (l.tr("Clear history?", "Xóa lịch sử?").into(),
                l.tr("Finished jobs leave the list for good. Your files stay.", "Các việc đã xong sẽ bị xóa hẳn khỏi danh sách. Tệp của bạn vẫn còn.").into(),
                [l.tr("Clear", "Xóa"), cancel], true, Act::ClearHistory),
            Self::TakeOut { stored, name, delete } => {
                let keep = l.tr("Keep in quarantine", "Giữ cách ly");
                if *delete {
                    (l.tr("Delete this file for good?", "Xóa vĩnh viễn tệp này?").into(), format!("{name} {}", l.tr("leaves this PC and does not go to the Recycle Bin. This cannot be undone.", "sẽ bị xóa khỏi máy, không vào Thùng rác. Không thể hoàn tác.")),
                        [l.tr("Delete for good", "Xóa vĩnh viễn"), keep], true, Act::Delete(stored.clone()))
                } else {
                    (l.tr("Restore this file?", "Khôi phục tệp này?").into(), format!("{name} {}", l.tr("may contain malware. Restore it only if you trust where it came from.", "có thể chứa mã độc. Chỉ khôi phục nếu bạn tin nguồn gửi.")),
                        [l.tr("Restore", "Khôi phục"), keep], true, Act::Restore(stored.clone()))
                }
            }
        };
        match frame(ui, &title, &text, &[Choice { text: yes, main: !safe_first, on: true }, Choice { text: no, main: safe_first, on: true }], &mut |_| {}) {
            Some(0) => { app.later(Command::Do(act)); ui.close(); }
            Some(_) => ui.close(),
            None => if ui.take_key(Key::Escape) { ui.close(); },
        }
    }
}

/// Says once for all files of a scan that they went to quarantine. They stay there unless the user takes one out.
pub struct Quarantined;

impl Quarantined {
    pub const KEY: &str = "quarantine";
    pub fn spec() -> Spec { Spec { size: (WIDE, 300.0), min: (WIDE, 0.0), ..spec(Self::KEY) } }
}

/// "2 dangerous files quarantined"
pub fn quarantined(n: usize, l: Lang) -> String {
    match l { Lang::En => format!("{n} dangerous {} quarantined", if n == 1 { "file" } else { "files" }), Lang::Vi => format!("Đã cách ly {n} tệp nguy hiểm") }
}

impl View for Quarantined {
    fn title(&self, _: Lang) -> String { "Gdra".into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let l = ui.lang;
        let entries: Vec<Entry> = app.scan.news().into_iter().cloned().collect();
        let used = frame(ui, &quarantined(entries.len(), l), if entries.len() == 1 { l.tr("It shows signs of malware. It is locked away and cannot run.", "Tệp này có dấu hiệu mã độc. Tệp đã bị khóa và không chạy được.") } else { l.tr("They show signs of malware. They are locked away and cannot run.", "Các tệp này có dấu hiệu mã độc. Chúng đã bị khóa và không chạy được.") },
            &[Choice { text: l.tr("Keep in quarantine", "Giữ cách ly"), main: true, on: true }], &mut |ui| {
            ui.space(16.0);
            let inner = Rect { w: ui.area.w - 2.0, ..ui.area };
            let mut height = 0.0;
            ui.within(inner, &mut |ui| for e in entries.iter().take(4) { height += scan::entry_height(ui, app, e); });
            ui.card(ID.at(30), &mut |ui| {
                let r = ui.row(height);
                ui.scroll(ID.at(31), r, &mut |ui| for (i, e) in entries.iter().enumerate() { scan::entry(ui, app, ID.at(100 + i), e); });
            });
        });
        // The last one was taken out.
        if used.is_some() || entries.is_empty() || ui.take_key(Key::Escape) { ui.close(); }
    }

    fn closed(&mut self, app: &mut App, _: Window) { app.scan.seen(); }
}

/// Asks for the name of a preset and saves the options of the Images page under it.
#[derive(Default)]
pub struct SavePreset { name: String, shown: bool }

impl SavePreset {
    pub fn spec() -> Spec { spec("preset") }
}

impl View for SavePreset {
    fn title(&self, _: Lang) -> String { "Gdra".into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        const FIELD: Id = ID.at(20);
        let (l, t) = (ui.lang, ui.theme);
        if !std::mem::replace(&mut self.shown, true) { ui.focus(FIELD); }
        // While the user types, the name is only in the text box.
        let ready = !Preset::clean_name(&self.name).is_empty() || ui.is_editing(FIELD);
        let buttons = [Choice { text: l.tr("Save", "Lưu"), main: true, on: ready }, Choice { text: l.tr("Cancel", "Hủy"), main: false, on: true }];
        let used = frame(ui, l.tr("Save preset", "Lưu mẫu"), "", &buttons, &mut |ui| {
            ui.space(4.0);
            let r = ui.row(32.0);
            if let Some(name) = field(ui, FIELD, r, &Field { name: l.tr("Preset name", "Tên mẫu"), value: &self.name, ..Field::default() }) { self.name = name; }
            ui.space(8.0);
            paragraph(ui, l.tr("A preset with the same name is replaced.", "Mẫu trùng tên sẽ được thay."), Style::Caption, t.text2);
        });
        match used {
            Some(0) if Preset::clean_name(&self.name).is_empty() => {}
            Some(0) => { app.save_preset(&self.name); ui.close(); }
            Some(_) => ui.close(),
            None => if ui.take_key(Key::Escape) { ui.close(); },
        }
    }
}

/// Shows the keys that are pressed (they come as `App::recorded` from the hook) and saves them.
pub struct SetShortcut { /** `None`: the wheel key of a drag, a single key. */ which: Option<Shortcut>, combo: Combo }

impl SetShortcut {
    pub const KEY: &str = "shortcut";
    pub fn spec() -> Spec { spec(Self::KEY) }
    pub fn new(which: Option<Shortcut>, app: &App) -> Self { Self { which, combo: saved(which, app.store.settings()) } }
}

fn saved(which: Option<Shortcut>, s: &Settings) -> Combo {
    match which { Some(w) => keys::parse(s.get("hotkeys"))[w as usize], None => Combo { mods: 0, vk: s.int("trigger") } }
}

impl View for SetShortcut {
    fn title(&self, _: Lang) -> String { "Gdra".into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        if let Some(c) = app.recorded.take() { self.combo = c; }
        let (l, t) = (ui.lang, ui.theme);
        let mut all = keys::parse(app.store.settings().get("hotkeys"));
        let error = self.which.and_then(|w| keys::problem(&all, w, self.combo)).map(|p| match p {
            Problem::NoModifier => l.tr("Add Ctrl, Alt or Win", "Thêm Ctrl, Alt hoặc Win").to_string(),
            Problem::UsedBy(s) => format!("{}: {}", l.tr("Already used for", "Đã dùng cho"), l.pick(s.label())),
        });
        let button = |en, vi, main| Choice { text: l.tr(en, vi), main, on: !main || error.is_none() };
        let mut buttons = vec![button("Save", "Lưu", true), button("Reset", "Đặt lại", false), button("Cancel", "Hủy", false)];
        let (title, text) = if self.which.is_some() {
            buttons.push(button("Turn off", "Tắt", false));
            buttons.swap(2, 3);
            (l.tr("Set a shortcut", "Đặt phím tắt"), l.tr("Press the keys you want. Use Ctrl, Alt or Win.", "Nhấn tổ hợp phím bạn muốn. Cần có Ctrl, Alt hoặc Win."))
        } else {
            (l.tr("Set the key", "Đặt phím"), l.tr("Press the key to use while dragging.", "Nhấn phím bạn muốn dùng khi đang kéo."))
        };
        let caps = self.combo.caps();
        let used = frame(ui, title, text, &buttons, &mut |ui| {
            ui.space(16.0);
            ui.card(ID.at(10), &mut |ui| {
                let r = ui.row(54.0);
                if caps.is_empty() { return label(ui, r, l.tr("Off", "Tắt"), Style::Body, Align::Center, Overflow::End, t.text2); }
                let caps: Vec<&str> = caps.iter().map(String::as_str).collect();
                let w = key_caps_width(ui, &caps);
                key_caps(ui, Rect { x: r.x + (r.w - w) / 2.0, w, ..r }, &caps);
            });
            // The line is always there, so the window does not jump.
            ui.space(8.0);
            let r = ui.row(16.0);
            if let Some(e) = &error { label(ui, r, e, Style::Caption, Align::Left, Overflow::End, t.danger); }
        });
        let mut save = None;
        match used {
            Some(0) => save = Some(self.combo),
            Some(1) => self.combo = saved(self.which, &Settings::default()),
            Some(2) if self.which.is_some() => save = Some(Combo::OFF),
            Some(_) => ui.close(),
            None => if ui.take_key(Key::Escape) { ui.close(); },
        }
        if let Some(c) = save {
            match self.which {
                Some(w) => { all[w as usize] = c; app.store.set("hotkeys", &keys::print(&all)); }
                None => app.store.set("trigger", &c.vk.to_string()),
            }
            ui.close();
        }
    }

    fn closed(&mut self, app: &mut App, _: Window) { app.later(Command::Keys); }
}
