//! The wheel: how it opens, how it looks, and which actions are on it in what order.
use super::{flag_row, keys_row, shortcut_row};
use crate::{app::App, domain::{modules, registry::{self, Descriptor, Mode}}, ui::{canvas::Rect, core::{Id, Role, Ui}, i18n::Lang, text::{Align, Overflow, Style}, wheel::ordered, widgets::*}, win::keys::{self, Shortcut}};

const ID: Id = Id::new("wheel");
const ROW: f32 = 40.0;
pub const ICON: char = '\u{E7C9}';
const HANDLE: char = '\u{E76F}';
const MODES: [Mode; 3] = [Mode::Convert, Mode::Tools, Mode::Actions];
/// Value of `wheel_season` for each item of the list on screen: off, by the calendar, then the four seasons.
const SEASONS: [&str; 6] = ["0", "5", "1", "2", "3", "4"];

#[derive(Default)]
pub struct State {
    /// The ring whose actions are listed, as in `MODES`.
    ring: usize,
    /// While its slider is dragged.
    dwell: Option<f32>,
    /// The action that is dragged, and the row it would go to.
    drag: Option<(&'static str, usize)>,
}

pub fn ui(state: &mut State, ui: &mut Ui, app: &mut App) {
    opening(state, ui, app);
    look(ui, app);
    items(state, ui, app);
}

fn opening(state: &mut State, ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    heading(ui, l.tr("Opening", "Cách mở"), false);
    ui.card(ID.at(0), &mut |ui| {
        let row = Row { icon: Some(ICON), name: l.tr("While dragging", "Khi đang kéo"), help: l.tr("Tap this key while you drag. Tap again for the next ring.", "Bấm phím này khi đang kéo. Bấm nữa để sang vòng kế."), ..Row::default() };
        let key = [keys::name(app.store.settings().int("trigger"))];
        keys_row(ui, ID.at(1), &row, app, None, &key, "");
        let row = Row { icon: Some('\u{E765}'), name: l.pick(Shortcut::Wheel.label()), help: l.tr("Nothing selected: uses the files you copied.", "Chưa chọn gì thì dùng tệp vừa sao chép."), ..Row::default() };
        shortcut_row(ui, ID.at(2), &row, app, Shortcut::Wheel);
        let row = Row { icon: Some('\u{E769}'), name: l.pick(Shortcut::Pause.label()), help: l.tr("Same as the switch above.", "Giống công tắc ở trên."), ..Row::default() };
        shortcut_row(ui, ID.at(3), &row, app, Shortcut::Pause);
        delay_row(state, ui, app);
    });
}

fn delay_row(state: &mut State, ui: &mut Ui, app: &mut App) {
    const SLIDER: f32 = 160.0;
    const VALUE: f32 = 64.0;
    let l = ui.lang;
    let row = Row { icon: Some('\u{E916}'), name: l.tr("Delay before a group opens", "Thời gian chờ mở nhóm"), help: l.tr("How long you hold over a group while dragging.", "Giữ trên nhóm bao lâu thì nhóm mở."), ..Row::default() };
    let now = state.dwell.unwrap_or(app.store.settings().int("dwell_ms") as f32 / 1000.0);
    let shown = seconds(now, l);
    setting_row(ui, ID.at(4), &row, VALUE + 8.0 + SLIDER, &mut |ui, r| {
        label(ui, r.at_left(VALUE, 20.0), &shown, Style::Strong, Align::Right, Overflow::End, ui.theme.text);
        let s = slider(ui, ID.at(4).at(0), r.at_right(SLIDER, 32.0), row.name, &shown, Range { min: 0.2, max: 2.0, step: 0.05 }, now);
        if s.value != now { state.dwell = Some(s.value); }
        if s.done { app.store.set("dwell_ms", &(s.value * 1000.0).round().to_string()); state.dwell = None; }
    });
}

/// One decimal when that is exact, else two.
fn seconds(v: f32, l: Lang) -> String {
    let decimals = if ((v * 100.0).round() as u32).is_multiple_of(10) { 1 } else { 2 };
    format!("{} {}", l.number(v as f64, decimals), l.tr("s", "giây"))
}

fn look(ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    heading(ui, l.tr("Look", "Hình thức"), false);
    ui.card(ID.at(10), &mut |ui| {
        let row = Row { icon: Some('\u{E790}'), name: l.tr("Seasonal look", "Theo mùa"), help: l.tr("Auto follows the calendar of your region.", "Tự động theo lịch của vùng bạn."), ..Row::default() };
        let names = [("Off", "Tắt"), ("Auto", "Tự động"), ("Spring", "Xuân"), ("Summer", "Hạ"), ("Autumn", "Thu"), ("Winter", "Đông")].map(|n| l.pick(n));
        let now = SEASONS.iter().position(|v| *v == app.store.settings().get("wheel_season")).unwrap_or(1);
        setting_row(ui, ID.at(11), &row, 160.0, &mut |ui, r| if let Some(i) = drop_down(ui, ID.at(11).at(0), r, row.name, &names, now) { app.store.set("wheel_season", SEASONS[i]); });
        let still = app.store.settings().flag("wheel_motion_off");
        let row = Row { icon: Some('\u{E7AD}'), name: l.tr("Reduce motion", "Giảm chuyển động"), help: l.tr("No growing, turning or falling leaves.", "Không phóng to, không xoay, không lá rơi."), ..Row::default() };
        if flag_row(ui, ID.at(12), &row, still) { app.set_flag("wheel_motion_off", !still); }
    });
}

fn items(state: &mut State, ui: &mut Ui, app: &mut App) {
    let l = ui.lang;
    let line = heading(ui, l.tr("Actions on the wheel", "Thao tác trên vòng"), true);
    let reset = l.tr("Reset", "Đặt lại");
    let w = button_width(ui, reset, None);
    let changed = ["wheel_hidden", "wheel_order"].iter().any(|k| !app.store.settings().get(k).is_empty());
    ui.enabled(changed, &mut |ui| if button(ui, ID.at(20), line.at_right(w, 32.0), reset, None, Look::Normal) {
        app.store.set("wheel_hidden", "");
        app.store.set("wheel_order", "");
    });
    let r = ui.row(32.0);
    let r = r.at_left(r.w.min(360.0), 32.0);
    if let Some(i) = segmented(ui, ID.at(21), r, l.tr("Ring", "Vòng"), &MODES.map(|m| l.pick(m.label())), state.ring) { state.ring = i; }
    ui.space(8.0);
    let (hidden, order) = (app.store.settings().get("wheel_hidden").to_string(), app.store.settings().get("wheel_order").to_string());
    let shown: Vec<Descriptor> = ordered(modules::ops(|m| app.module_on(m.id)).filter(|d| d.mode == MODES[state.ring]), &order);
    let mut moved = None;
    ui.card(ID.at(22), &mut |ui| {
        let top = ui.area.y;
        for (i, d) in shown.iter().enumerate() {
            match item(ui, d, i, shown.len(), !hidden.split(',').any(|h| h == d.id)) {
                Some(Used::Show(on)) => app.store.set("wheel_hidden", &with(&hidden, d.id, !on)),
                Some(Used::Move(to)) => moved = Some((d.id, to)),
                Some(Used::Drag(y)) => state.drag = Some((d.id, (((y - top) / ROW).max(0.0) as usize).min(shown.len() - 1))),
                Some(Used::Drop) => moved = state.drag.take(),
                None => {}
            }
        }
        if let Some((id, to)) = state.drag { drop_line(ui, top, shown.iter().position(|d| d.id == id).unwrap_or(to), to); }
    });
    if let Some((id, to)) = moved { app.store.set("wheel_order", &move_to(&order, &shown, id, to)); }
}

enum Used { Show(bool), Move(usize), Drag(f32), Drop }

/// Row `i` of `count`.
fn item(ui: &mut Ui, d: &Descriptor, i: usize, count: usize, on: bool) -> Option<Used> {
    let (id, l, t, r) = (Id::new(d.id), ui.lang, ui.theme, ui.row(ROW));
    let name = match d.group { Some(g) => [l.pick(g), " › ", l.pick(d.label)].concat(), None => l.pick(d.label).to_string() };
    let row = ui.node(id, r, Role::ListItem, &name, "");
    ui.divider(r);
    let parts = [id.at(0), id.at(1), id.at(2)];
    let lit = row.hot || parts.iter().any(|p| ui.is_focused(*p));
    ui.note(r, lit);
    if let Some(c) = ui.canvas().filter(|_| lit) { c.fill(r, 0.0, t.subtle); }
    let mut used = None;
    let inner = r.cut_left(16.0).cut_right(8.0);
    if check_box(ui, parts[0], inner.cut_right(if lit { 32.0 * 3.0 + 24.0 } else { 40.0 }), &name, &name, on) { used = Some(Used::Show(!on)); }
    let handle = inner.at_right(32.0, 32.0);
    let grip = ui.node(id.at(3), handle, Role::Thumb, "", "");
    let color = if grip.hot { t.text } else { t.text2 };
    if ui.is_enabled() { ui.draw_text(HANDLE.encode_utf8(&mut [0; 4]), Style::Icon, handle, Align::Center, Overflow::End, color); }
    if let Some(p) = grip.drag { used = Some(Used::Drag(p.y)); }
    if grip.released { used = Some(Used::Drop); }
    if lit {
        let down = handle.x - 44.0;
        for (k, x, icon, name, can, to) in [(1, down - 44.0, icon::CHEVRON_UP, l.tr("Move up", "Chuyển lên"), i > 0, i.wrapping_sub(1)), (2, down, icon::CHEVRON_DOWN, l.tr("Move down", "Chuyển xuống"), i + 1 < count, i + 1)] {
            ui.enabled(can, &mut |ui| if icon_button(ui, parts[k], Rect { x, ..handle }, icon, name) { used = Some(Used::Move(to)); });
        }
    }
    used
}

/// Where the dragged row would go: above row `to` when it moves up, below it when it moves down.
fn drop_line(ui: &mut Ui, top: f32, from: usize, to: usize) {
    let y = top + (to + (to > from) as usize) as f32 * ROW;
    let r = Rect { x: ui.area.x, y: y - 1.0, w: ui.area.w, h: 2.0 };
    ui.node(ID.at(23), r, Role::Image, "", "");
    let color = ui.theme.accent;
    if let Some(c) = ui.canvas() { c.fill(r, 0.0, color); }
}

/// The list of ids `list` with or without `id`.
fn with(list: &str, id: &str, there: bool) -> String {
    let others = list.split(',').filter(|x| !x.is_empty() && *x != id);
    others.chain(there.then_some(id)).collect::<Vec<_>>().join(",")
}

/// The saved order after `id` became number `to` of the actions in `shown`. Empty when that is the order of the registry,
/// so that actions of later versions come where they belong.
fn move_to(order: &str, shown: &[Descriptor], id: &str, to: usize) -> String {
    let mut all: Vec<&str> = ordered(registry::all(), order).iter().map(|d| d.id).collect();
    let at = |all: &[&str], id: &str| all.iter().position(|x| *x == id);
    let (Some(from), Some(target)) = (at(&all, id), shown.get(to)) else { return order.into() };
    // Where the other one is before anything moves is also where this one goes, from above and from below.
    let Some(place) = at(&all, target.id) else { return order.into() };
    let one = all.remove(from);
    all.insert(place, one);
    if registry::all().map(|d| d.id).eq(all.iter().copied()) { String::new() } else { all.join(",") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(order: &str, mode: Mode) -> Vec<Descriptor> { ordered(registry::all().filter(|d| d.mode == mode), order) }
    fn ids(list: &[Descriptor]) -> Vec<&'static str> { list.iter().map(|d| d.id).collect() }

    #[test]
    fn an_action_moves_within_its_ring_and_the_others_stay() {
        let before = ring("", Mode::Convert);
        let first = before[0].id;
        let order = move_to("", &before, first, 2);
        let after = ring(&order, Mode::Convert);
        assert_eq!(ids(&after)[..3], [before[1].id, before[2].id, first]);
        assert_eq!(ids(&after)[3..], ids(&before)[3..]);
        for mode in [Mode::Tools, Mode::Actions] { assert_eq!(ids(&ring(&order, mode)), ids(&ring("", mode))); }
        let last = after.len() - 1;
        let order = move_to(&order, &after, after[last].id, 0);
        assert_eq!(ids(&ring(&order, Mode::Convert))[..2], [after[last].id, after[0].id]);
    }

    #[test]
    fn moving_back_leaves_nothing_to_reset() {
        let before = ring("", Mode::Tools);
        let order = move_to("", &before, before[0].id, 1);
        assert!(!order.is_empty());
        assert_eq!(move_to(&order, &ring(&order, Mode::Tools), before[0].id, 0), "");
        assert_eq!(move_to("", &before, before[1].id, 1), "");
        assert_eq!(move_to("x", &before, "gone", 1), "x");
    }

    #[test]
    fn an_order_of_an_older_version_keeps_what_it_did_not_know() {
        let list = ring("convert.image.png,gone", Mode::Convert);
        assert_eq!((list[0].id, list.len()), ("convert.image.png", ring("", Mode::Convert).len()));
        let order = move_to("convert.image.png,gone", &list, list[1].id, 0);
        assert_eq!(ids(&ring(&order, Mode::Convert))[..2], [list[1].id, "convert.image.png"]);
    }

    #[test]
    fn hiding_keeps_the_list_clean() {
        assert_eq!((with("", "a", true), with("a,b", "a", false), with("a,,b", "b", true), with("a", "a", false)), ("a".into(), "b".into(), "a,b".into(), String::new()));
    }

    #[test]
    fn seconds_are_short() {
        assert_eq!([seconds(1.0, Lang::En), seconds(1.0, Lang::Vi), seconds(0.25, Lang::En), seconds(1.95, Lang::Vi)], ["1.0 s", "1,0 giây", "0.25 s", "1,95 giây"]);
    }
}
