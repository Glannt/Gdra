//! The main window: navigation at the left, one page at the right. To add a page, add a row to `PAGES`.
use super::{canvas::Rect, core::{Id, Ui}, i18n::Lang, pages::{activity, audio, files, general, images, menu, scan, wheel}, text::{Align, Overflow, Style}, widgets::*, window::{Kind, Spec, View}};
use crate::{app::{App, Command, store::Notice}, domain::{modules::MODULES, registry::Text, settings::Window}};

pub const KEY: &str = "main";

struct Page {
    id: &'static str,
    icon: char,
    /// `None`: the page of the module with this id, which knows its name.
    name: Option<Text>,
    purpose: Text,
    draw: fn(&mut MainWindow, &mut Ui, &mut App),
}

/// Lines in the navigation come before these.
const NEW_GROUP: [&str; 2] = ["wheel", "activity"];
/// This page takes the height of the window and scrolls its parts by itself.
const FILLS: &str = "images";
/// In a window lower than this, such a page has no line about its purpose.
const LOW: f32 = 560.0;

static PAGES: &[Page] = &[
    Page { id: "images", icon: images::ICON, name: None, purpose: ("Compress or convert images. Originals never change.", "Nén hoặc chuyển đổi ảnh. Ảnh gốc không bao giờ bị sửa."), draw: |main, ui, app| images::ui(&mut main.images, ui, app) },
    Page { id: "audio", icon: audio::ICON, name: None, purpose: ("Convert audio files and read their details.", "Chuyển đổi tệp âm thanh và xem thông tin của chúng."), draw: |_, ui, app| audio::ui(ui, app) },
    Page { id: "files", icon: files::ICON, name: None, purpose: ("Everyday file actions, and a shortcut that turns the clipboard into a file.", "Thao tác tệp hằng ngày và phím tắt lưu clipboard thành tệp."), draw: |_, ui, app| files::ui(ui, app) },
    Page { id: "scan", icon: scan::ICON, name: None, purpose: ("Checks images for hidden code before Gdra opens them.", "Kiểm tra mã ẩn trong ảnh trước khi Gdra mở."), draw: |_, ui, app| scan::ui(ui, app) },
    Page { id: "wheel", icon: wheel::ICON, name: None, purpose: ("Drag files in Explorer, tap a key, drop on an action.", "Kéo tệp trong Explorer, bấm một phím, thả vào thao tác."), draw: |main, ui, app| wheel::ui(&mut main.wheel, ui, app) },
    Page { id: "menu", icon: menu::ICON, name: None, purpose: ("Gdra actions when you right-click a file.", "Thao tác của Gdra khi bấm chuột phải vào tệp."), draw: |_, ui, app| menu::ui(ui, app) },
    Page { id: "activity", icon: '\u{E81C}', name: Some(("Activity", "Hoạt động")), purpose: ("What Gdra has done and is doing now.", "Những việc Gdra đã làm và đang làm."), draw: |main, ui, app| activity::ui(&mut main.activity, ui, app) },
    Page { id: "general", icon: '\u{E713}', name: Some(("General", "Cài đặt chung")), purpose: ("", ""), draw: |_, ui, app| general::ui(ui, app) },
];

impl Page {
    fn is_module(&self) -> bool { self.name.is_none() }
    fn name(&self, lang: Lang) -> &'static str {
        lang.pick(self.name.or_else(|| MODULES.iter().find(|m| m.id == self.id).map(|m| m.label)).unwrap_or(("", "")))
    }
}

/// What the pages remember while the window is open.
#[derive(Default)]
pub struct MainWindow { pub(super) images: images::State, wheel: wheel::State, activity: activity::State }

impl MainWindow {
    pub fn spec(app: &App) -> Spec { Spec { key: KEY, kind: Kind::Main, size: (1120.0, 700.0), min: (640.0, 480.0), saved: app.store.settings().window() } }
}

/// Below this width the navigation shows only icons.
const NARROW: f32 = 860.0;
const ID: Id = Id::new("main");
const NAV: Id = Id::new("nav");
const SWITCH_ID: Id = Id::new("module");

impl View for MainWindow {
    fn title(&self, _: Lang) -> String { "Gdra".into() }

    fn ui(&mut self, ui: &mut Ui, app: &mut App) {
        let (all, narrow) = (ui.area, ui.area.w < NARROW);
        let nav = if narrow { 48.0 } else { 240.0 };
        let pad = if narrow { 4.0 } else { 8.0 };
        let current = app.store.settings().get("page").to_string();
        ui.within(Rect { w: nav, ..all }.inset(pad, 8.0), &mut |ui| ui.group(NAV, &mut |ui| for (i, p) in PAGES.iter().enumerate() { nav_entry(ui, app, i, p, p.id == current, narrow); }));
        let page = PAGES.iter().find(|p| p.id == app.store.settings().get("page")).unwrap_or(&PAGES[0]);
        ui.within(all.cut_left(nav), &mut |ui| show(self, ui, app, page, if narrow { 16.0 } else { 24.0 }));
    }

    fn closed(&mut self, app: &mut App, at: Window) {
        app.store.set("window", &at.to_string());
        app.images.preview.clear();
        app.scan.hide();
        app.ffmpeg.forget();
    }
}

fn nav_entry(ui: &mut Ui, app: &mut App, i: usize, p: &Page, selected: bool, narrow: bool) {
    if NEW_GROUP.contains(&p.id) {
        ui.space(4.0);
        let line = ui.row(1.0).inset(4.0, 0.0);
        let color = ui.theme.divider;
        if let Some(c) = ui.canvas() { c.rule(line, color); }
        ui.space(8.0);
    }
    let r = ui.row(36.0);
    ui.space(4.0);
    let (name, off) = (p.name(ui.lang), p.is_module() && !app.module_on(p.id));
    if nav_item(ui, NAV.at(i), r, &Nav { icon: p.icon, name, selected, off }) { app.store.set("page", p.id); }
    if narrow { ui.tip(&if off { format!("{name} ({})", ui.lang.tr("Off", "Tắt")) } else { name.to_string() }); }
}

/// A column in the middle of the area, no wider than text and settings are easy to read. A page that fills the window has
/// parts beside each other and takes all of it.
fn column(ui: &Ui, pad: f32, page: &Page) -> Rect {
    let w = (ui.area.w - 2.0 * pad).min(if page.id == FILLS { f32::INFINITY } else { 1000.0 });
    Rect { x: ui.area.x + (ui.area.w - w) / 2.0, w, ..ui.area }
}

fn show(main: &mut MainWindow, ui: &mut Ui, app: &mut App, page: &Page, pad: f32) {
    let on = !page.is_module() || app.module_on(page.id);
    let head = column(ui, pad, page);
    let used = ui.within(head, &mut |ui| {
        ui.space(12.0);
        notice(ui, app);
        let r = ui.row(32.0);
        let (l, t, name) = (ui.lang, ui.theme, page.name(ui.lang));
        ui.text_node(r, super::core::Role::Heading, name, t.text);
        ui.draw_text(name, Style::Title, r.cut_right(120.0), Align::Left, Overflow::End, t.text);
        if page.is_module() && labelled_switch(ui, SWITCH_ID, r.at_right(120.0, 32.0), name, on) { app.set_module(page.id, !on); }
        if page.purpose.0.is_empty() || page.id == FILLS && ui.area.bottom() < LOW { return; }
        ui.space(4.0);
        paragraph(ui, l.pick(page.purpose), Style::Body, t.text2);
    });
    let body = Rect { y: ui.area.y + used, h: ui.area.h - used, ..ui.area };
    if page.id == FILLS { ui.within(column(ui, pad, page).intersect(body), &mut |ui| ui.enabled(on, &mut |ui| (page.draw)(main, ui, app))); return; }
    // Every page has its own scroll position.
    let id = ID.at(PAGES.iter().position(|p| p.id == page.id).unwrap_or(0));
    ui.scroll(id, body, &mut |ui| {
        let used = ui.within(column(ui, pad, page), &mut |ui| ui.enabled(on, &mut |ui| (page.draw)(main, ui, app)));
        ui.space(used + 24.0);
    });
}

/// What went wrong with the Explorer menu or the settings file.
fn notice(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    if let Some(why) = &app.menu_error {
        let text = format!("{}: {}", l.tr("Could not add the Explorer menu", "Không thêm được menu Explorer"), super::notice::reason(why, l));
        if info_bar(ui, ID.at(101), &text, "", true).is_some() { app.menu_error = None; }
        ui.space(12.0);
        return;
    }
    let Some(n) = app.store.notice.clone() else { return };
    let open = l.tr("Open folder", "Mở thư mục");
    let (text, button) = match n {
        Notice::Damaged(_) => (l.tr("The settings file was damaged, so Gdra started with default settings. A copy of the old file was kept.", "Tệp cài đặt bị hỏng nên Gdra dùng cài đặt mặc định. Bản cũ vẫn được giữ lại."), open),
        Notice::NotSaved => (l.tr("Settings cannot be saved. Changes last until you exit Gdra.", "Không lưu được cài đặt. Thay đổi chỉ giữ tới khi bạn thoát Gdra."), open),
        Notice::Newer => (l.tr("These settings come from a newer Gdra. Changes are not saved.", "Cài đặt này thuộc bản Gdra mới hơn. Thay đổi sẽ không được lưu."), ""),
    };
    match info_bar(ui, ID.at(100), text, button, false) {
        Some(Bar::Button) => app.later(Command::Open(app.dir.clone())),
        Some(Bar::Close) => app.store.notice = None,
        None => {}
    }
    ui.space(12.0);
}
