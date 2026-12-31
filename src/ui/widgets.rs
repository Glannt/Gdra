//! The controls of the design. Each takes its box and answers what the user did; none keeps state of its own.
use super::{
    canvas::{Color, Pt, Rect},
    core::{Id, Key, Response, Role, Ui, visible_rows},
    text::{Align, Overflow, Style},
    theme::Theme,
};
use crate::domain::pixels::Pixels;

/// Code points of Segoe Fluent Icons, the same in Segoe MDL2 Assets.
pub mod icon {
    pub const CHECK: char = '\u{E73E}';
    pub const CHEVRON_DOWN: char = '\u{E70D}';
    pub const CHEVRON_UP: char = '\u{E70E}';
    pub const CLOSE: char = '\u{E711}';
    pub const EDIT: char = '\u{E70F}';
    pub const FAILED: char = '\u{EA39}';
    pub const FLIP: char = '\u{E8AB}';
    pub const WARNING: char = '\u{E7BA}';
}

const CONTROL: f32 = 32.0;
const RADIUS: f32 = 4.0;
/// Edge plus padding of controls that hold text at their left.
const PAD: f32 = 12.0;

fn draw_icon(ui: &mut Ui, c: char, style: Style, r: Rect, color: Color) {
    ui.draw_text(c.encode_utf8(&mut [0; 4]), style, r, Align::Center, Overflow::End, color);
}

/// Fill of something that is only seen while it is used.
fn subtle(t: &Theme, r: Response) -> Option<Color> { if r.pressed { Some(t.subtle_press) } else if r.hot { Some(t.subtle) } else { None } }

fn accent(t: &Theme, r: Response) -> Color { if r.pressed { t.accent_press } else if r.hot { t.accent_hover } else { t.accent } }

fn control(ui: &Ui, r: Response) -> Color {
    let t = ui.theme;
    if !ui.is_enabled() { t.ctl_dis } else if r.pressed { t.ctl_press } else if r.hot { t.ctl_hover } else { t.ctl }
}

fn ink(ui: &Ui, color: Color) -> Color { if ui.is_enabled() { color } else { ui.theme.disabled } }

// ---- text

/// One line, or as many as `r` has room for with `Overflow::Wrap`.
pub fn label(ui: &mut Ui, r: Rect, s: &str, style: Style, align: Align, overflow: Overflow, color: Color) {
    let color = ink(ui, color);
    ui.text_node(r, Role::Text, s, color);
    ui.draw_text(s, style, r, align, overflow, color);
}

/// Wrapped text over the whole width; takes the height it needs.
pub fn paragraph(ui: &mut Ui, s: &str, style: Style, color: Color) {
    let h = ui.text.measure(s, style, ui.area.w).1;
    let r = ui.row(h);
    label(ui, r, s, style, Align::Left, Overflow::Wrap, color);
}

/// Title of a group of rows. The answer is its line, for a button at the right when `tall`.
pub fn heading(ui: &mut Ui, s: &str, tall: bool) -> Rect {
    let (above, h, below) = if tall { (14.0, 32.0, 6.0) } else { (20.0, 20.0, 8.0) };
    ui.space(above);
    let r = ui.row(h);
    ui.space(below);
    let color = ui.theme.text;
    ui.text_node(r, Role::Heading, s, color);
    ui.draw_text(s, Style::Strong, r, Align::Left, Overflow::End, color);
    r
}

// ---- controls

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Look { Normal, /** The one main action; Enter does it too. */ Accent }

pub fn button_width(ui: &Ui, label: &str, icon: Option<char>) -> f32 {
    let icon = if icon.is_some() { 16.0 + 8.0 } else { 0.0 };
    (ui.text.measure(label, Style::Body, f32::INFINITY).0 + icon + 2.0 * (PAD + 1.0)).ceil().max(88.0)
}

pub fn button(ui: &mut Ui, id: Id, r: Rect, label: &str, icon: Option<char>, look: Look) -> bool {
    let u = ui.node(id, r, Role::Button, label, "");
    ui.tag((icon, look));
    let (t, on) = (ui.theme, ui.is_enabled());
    let main = look == Look::Accent && on;
    let (fill, text) = if main { (accent(t, u), t.on_accent) } else { (control(ui, u), if u.pressed { t.text2 } else { ink(ui, t.text) }) };
    if let Some(c) = ui.canvas() {
        c.fill(r, RADIUS, fill);
        if !main { c.stroke(r, RADIUS, 1.0, t.ctl_stroke); }
    }
    let inner = r.inset(PAD + 1.0, 0.0);
    if let Some(icon) = icon {
        let width = (ui.text.measure(label, Style::Body, f32::INFINITY).0 + 24.0).min(inner.w);
        let content = inner.inset((inner.w - width) / 2.0, 0.0);
        draw_icon(ui, icon, Style::Icon, content.at_left(16.0, 16.0), text);
        ui.draw_text(label, Style::Body, content.cut_left(24.0), Align::Left, Overflow::End, text);
    } else {
        ui.draw_text(label, Style::Body, inner, Align::Center, Overflow::End, text);
    }
    ui.focus_ring(r, RADIUS, u.focused);
    u.clicked || main && ui.take_key(Key::Enter)
}

/// Text that does something, without the look of a button.
pub fn link(ui: &mut Ui, id: Id, r: Rect, text: &str) -> bool {
    let w = ui.text.measure(text, Style::Caption, f32::INFINITY).0.ceil();
    let r = Rect { x: r.x - 4.0, w: (w + 8.0).min(r.w + 4.0), ..r };
    let u = ui.node(id, r, Role::Button, text, "");
    let t = ui.theme;
    if let (Some(fill), Some(c)) = (subtle(t, u), ui.canvas()) { c.fill(r, RADIUS, fill); }
    let color = ink(ui, t.accent);
    ui.draw_text(text, Style::Caption, r.inset(4.0, 0.0), Align::Left, Overflow::End, color);
    ui.focus_ring(r, RADIUS, u.focused);
    u.clicked
}

/// Square button with only an icon; `name` is what a screen reader says.
pub fn icon_button(ui: &mut Ui, id: Id, r: Rect, icon: char, name: &str) -> bool {
    let u = ui.node(id, r, Role::Button, name, "");
    ui.tag(icon);
    let t = ui.theme;
    if let (Some(fill), Some(c)) = (subtle(t, u), ui.canvas()) { c.fill(r, RADIUS, fill); }
    let color = if u.pressed { t.text2 } else { ink(ui, t.text) };
    draw_icon(ui, icon, Style::Icon, r, color);
    ui.focus_ring(r, RADIUS, u.focused);
    u.clicked
}

/// Width of a switch with its "On" or "Off" to the left.
pub const SWITCH: f32 = 40.0;

/// `r` is as wide as the switch. True when the user turned it over.
pub fn switch(ui: &mut Ui, id: Id, r: Rect, name: &str, on: bool) -> bool {
    let r = r.at_right(SWITCH, 20.0);
    let around = r.inset(-4.0, -4.0);
    let u = ui.node(id, around, Role::Switch, name, "");
    ui.checked(on);
    let (t, live) = (ui.theme, ui.is_enabled());
    let (fill, knob) = match (on, live) {
        (true, true) => (Some(accent(t, u)), t.on_accent),
        (true, false) => (Some(t.disabled), t.popup),
        (false, true) => (subtle(t, u), t.text2),
        (false, false) => (None, t.disabled),
    };
    let edge = ink(ui, t.strong);
    if let Some(c) = ui.canvas() {
        if let Some(fill) = fill { c.fill(r, 10.0, fill); }
        if !on { c.stroke(r, 10.0, 1.0, edge); }
        c.dot(Pt { x: if on { r.right() - 10.0 } else { r.x + 10.0 }, y: r.y + 10.0 }, 12.0, knob);
    }
    ui.focus_ring(around, 14.0, u.focused);
    u.clicked
}

/// The switch of a settings row: "On" or "Off" to the left of it.
pub fn labelled_switch(ui: &mut Ui, id: Id, r: Rect, name: &str, on: bool) -> bool {
    let (state, color) = (if on { ui.lang.tr("On", "Bật") } else { ui.lang.tr("Off", "Tắt") }, ui.theme.text);
    label(ui, r.cut_right(SWITCH + 8.0), state, Style::Body, Align::Right, Overflow::End, color);
    switch(ui, id, r, name, on)
}

/// Box and text; the whole of `r` can be clicked. With an empty `text`, give the name of what it stands for as `name`.
pub fn check_box(ui: &mut Ui, id: Id, r: Rect, name: &str, text: &str, on: bool) -> bool {
    // The focus ring goes round the box.
    let around = Rect { x: r.x - 4.0, w: r.w + 8.0, ..r };
    let u = ui.node(id, around, Role::CheckBox, name, "");
    ui.checked(on);
    let (t, live) = (ui.theme, ui.is_enabled());
    let square = r.at_left(20.0, 20.0);
    let edge = ink(ui, t.strong);
    let fill = if on { Some(if live { accent(t, u) } else { t.disabled }) } else { subtle(t, u) };
    if let Some(c) = ui.canvas() {
        if let Some(fill) = fill { c.fill(square, RADIUS, fill); }
        if !on { c.stroke(square, RADIUS, 1.0, edge); }
    }
    if on { draw_icon(ui, icon::CHECK, Style::IconS, square, if live { t.on_accent } else { t.popup }); }
    let color = ink(ui, t.text);
    ui.draw_text(text, Style::Body, r.cut_left(20.0 + 8.0), Align::Left, Overflow::End, color);
    ui.focus_ring(square.inset(-4.0, -4.0), RADIUS + 4.0, u.focused);
    u.clicked
}

#[derive(Clone, Copy)]
pub struct Range { pub min: f32, pub max: f32, pub step: f32 }

impl Range {
    fn snap(self, v: f32) -> f32 { (self.min + ((v - self.min) / self.step).round() * self.step).clamp(self.min, self.max) }
    /// Where in a slider at `r` the middle of the thumb is for `v`.
    fn to_x(self, v: f32, r: Rect) -> f32 { r.x + THUMB / 2.0 + (v - self.min) / (self.max - self.min) * (r.w - THUMB) }
    fn at_x(self, x: f32, r: Rect) -> f32 { self.snap(self.min + (x - r.x - THUMB / 2.0) / (r.w - THUMB) * (self.max - self.min)) }
    fn by_key(self, v: f32, k: Key) -> f32 {
        self.snap(match k {
            Key::Left | Key::Down => v - self.step,
            Key::Right | Key::Up => v + self.step,
            Key::PageDown => v - 10.0 * self.step,
            Key::PageUp => v + 10.0 * self.step,
            Key::Home => self.min,
            Key::End => self.max,
            _ => v,
        })
    }
}

const THUMB: f32 = 18.0;

/// What the user did to a slider. Show `value` at once; save it when `done`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Slide { pub value: f32, pub done: bool }

/// `shown`: the value as text, for a screen reader.
pub fn slider(ui: &mut Ui, id: Id, r: Rect, name: &str, shown: &str, range: Range, value: f32) -> Slide {
    let u = ui.node(id, r, Role::Slider, name, shown);
    ui.tag(value.to_bits());
    let t = ui.theme;
    let mid = Pt { x: range.to_x(value, r), y: r.y + r.h / 2.0 };
    let (track, filled, edge) = (ink(ui, t.strong), ink(ui, t.accent), ink(ui, t.strong));
    let dot = if u.pressed { 8.0 } else if u.hot { 12.0 } else { 10.0 };
    if let Some(c) = ui.canvas() {
        let line = r.at_left(r.w, 4.0);
        // Two parts, so the translucent track does not show through the filled one, and none lies under the thumb.
        c.fill(Rect { w: mid.x - r.x, ..line }, 2.0, filled);
        c.fill(line.cut_left(mid.x - r.x), 2.0, track);
        c.dot(mid, THUMB, t.thumb);
        c.ring(mid, THUMB, 1.0, edge);
        c.dot(mid, dot, filled);
    }
    ui.focus_ring(r, RADIUS, u.focused);
    match (u.drag, u.key) {
        (Some(p), _) => Slide { value: range.at_x(p.x, r), done: false },
        (_, Some(k)) => Slide { value: range.by_key(value, k), done: true },
        _ => Slide { value, done: u.released },
    }
}

/// One of some, from a native menu; the answer is the item the user took.
pub fn drop_down(ui: &mut Ui, id: Id, r: Rect, name: &str, items: &[&str], chosen: usize) -> Option<usize> {
    if choice(ui, id, r, name, items.get(chosen).unwrap_or(&"")) { ui.menu(id, r, items, chosen); }
    ui.picked(id).filter(|i| *i < items.len() && *i != chosen)
}

/// Shows the chosen value; true when its menu must open.
pub fn choice(ui: &mut Ui, id: Id, r: Rect, name: &str, value: &str) -> bool {
    let u = ui.node(id, r, Role::Choice, name, value);
    let (t, fill) = (ui.theme, control(ui, u));
    if let Some(c) = ui.canvas() {
        c.fill(r, RADIUS, fill);
        c.stroke(r, RADIUS, 1.0, t.ctl_stroke);
    }
    let inner = r.inset(PAD, 0.0);
    let (text, arrow) = (ink(ui, t.text), ink(ui, t.text2));
    ui.draw_text(value, Style::Body, inner.cut_right(12.0 + 8.0), Align::Left, Overflow::End, text);
    draw_icon(ui, icon::CHEVRON_DOWN, Style::IconS, inner.at_right(12.0, 12.0), arrow);
    ui.focus_ring(r, RADIUS, u.focused);
    u.clicked
}

/// One of a few; the answer is the segment the user took.
pub fn segmented(ui: &mut Ui, id: Id, r: Rect, name: &str, items: &[&str], chosen: usize) -> Option<usize> {
    let t = ui.theme;
    ui.node(id, r, Role::Group, name, "");
    if let Some(c) = ui.canvas() {
        c.fill(r, RADIUS, t.ctl);
        c.stroke(r, RADIUS, 1.0, t.ctl_stroke);
    }
    // Every text is measured as if chosen, so nothing moves when the choice does.
    let need = |ui: &Ui, s: &str| ui.text.measure(s, Style::Strong, f32::INFINITY).0 + 2.0 * 10.0;
    let spare = (r.w - items.iter().map(|s| need(ui, s)).sum::<f32>()) / items.len() as f32;
    let (mut x, mut taken) = (r.x, None);
    ui.group(id, &mut |ui| {
        for (i, s) in items.iter().enumerate() {
            let part = Rect { x, w: need(ui, s) + spare, ..r };
            x += part.w;
            let u = ui.node(id.at(i), part, Role::Radio, s, "");
            ui.checked(i == chosen);
            let (mut style, mut color) = (Style::Body, t.text2);
            if i == chosen {
                (style, color) = (Style::Strong, t.text);
                let edge = if ui.is_enabled() { t.strong } else { t.ctl_stroke };
                if let Some(c) = ui.canvas() {
                    c.fill(part, RADIUS, t.seg_on);
                    c.stroke(part, RADIUS, 1.0, edge);
                }
            } else if let Some(fill) = subtle(t, u) {
                color = t.text;
                if let Some(c) = ui.canvas() { c.fill(part, RADIUS, fill); }
            }
            let color = ink(ui, color);
            ui.draw_text(s, style, part.inset(4.0, 0.0), Align::Center, Overflow::End, color);
            ui.focus_ring(part, RADIUS, u.focused);
            if (u.clicked || u.entered) && i != chosen { taken = Some(i); }
        }
    });
    taken
}

#[derive(Default)]
pub struct Field<'a> {
    pub name: &'a str,
    pub value: &'a str,
    pub unit: &'a str,
    /// Keeps its end when it is too long.
    pub path: bool,
    pub invalid: bool,
}

/// The answer is what the user typed, once, when the text box closes.
pub fn field(ui: &mut Ui, id: Id, r: Rect, f: &Field) -> Option<String> {
    let u = ui.node(id, r, Role::Field, f.name, f.value);
    let editing = ui.is_editing(id);
    ui.tag((f.unit, editing, f.invalid));
    let (t, on) = (ui.theme, ui.is_enabled());
    // The table has no pressed look: the press starts the editing.
    let fill = if editing { t.field_edit } else { control(ui, Response { pressed: false, ..u }) };
    if let Some(c) = ui.canvas() {
        c.fill(r, RADIUS, fill);
        c.stroke(r, RADIUS, 1.0, if f.invalid { t.danger } else { t.ctl_stroke });
        let line = if editing { Some((2.0, t.accent)) } else if on { Some((1.0, t.strong)) } else { None };
        if let Some((h, color)) = line.filter(|_| !f.invalid) {
            let rows = c.clip(Rect::new(r.x, r.bottom() - h, r.w, h));
            c.fill(r, RADIUS, color);
            c.unclip(rows);
        }
    }
    let inner = r.inset(PAD, 0.0);
    let (text, unit) = (ink(ui, t.text), ink(ui, t.text2));
    let gap = if f.unit.is_empty() { 0.0 } else { ui.text.measure(f.unit, Style::Body, f32::INFINITY).0 + 8.0 };
    ui.draw_text(f.value, Style::Body, inner.cut_right(gap), Align::Left, if f.path { Overflow::Middle } else { Overflow::End }, text);
    ui.draw_text(f.unit, Style::Body, inner, Align::Right, Overflow::End, unit);
    ui.focus_ring(r, RADIUS, u.focused && !editing);
    if (u.clicked || u.drag.is_some()) && !editing { ui.edit(id, inner.cut_right(gap), f.value); }
    ui.edited(id)
}

// ---- rows

#[derive(Default)]
pub struct Row<'a> {
    pub icon: Option<char>,
    pub name: &'a str,
    pub help: &'a str,
    /// The help says what went wrong.
    pub danger: bool,
    /// The name is that of a thing, not of a setting.
    pub strong: bool,
    /// No room for an icon, where no row of the card has one.
    pub flush: bool,
}

impl Row<'_> { fn text_x(&self) -> f32 { if self.flush { 16.0 } else { 16.0 + 20.0 + 16.0 } } }

/// Width of the text, and the heights of name and help, beside a control of `width`.
fn row_text(ui: &Ui, row: &Row, width: f32) -> (f32, f32, f32) {
    let taken = if width > 0.0 { width + 16.0 } else { 0.0 };
    let text = (ui.area.w - row.text_x() - 16.0 - taken).max(0.0);
    let height = |s: &str, style| if s.is_empty() { 0.0 } else { ui.text.measure(s, style, text).1 };
    (text, height(row.name, if row.strong { Style::Strong } else { Style::Body }), height(row.help, Style::Caption))
}
/// How high `setting_row` makes this row.
pub fn setting_height(ui: &Ui, row: &Row, width: f32) -> f32 { let (_, name, help) = row_text(ui, row, width); (name + help + 24.0).max(64.0) }

/// A row of a settings card: icon, name, help and a control of `width` that `f` draws in its box at the right.
pub fn setting_row(ui: &mut Ui, id: Id, row: &Row, width: f32, f: &mut dyn FnMut(&mut Ui, Rect)) {
    let (text, name, help) = row_text(ui, row, width);
    let r = ui.row(setting_height(ui, row, width));
    ui.node(id, r, Role::Group, row.name, row.help);
    ui.tag((row.icon, row.danger));
    ui.divider(r);
    let t = ui.theme;
    let (main, second) = (ink(ui, t.text), ink(ui, if row.danger { t.danger } else { t.text2 }));
    if let Some(icon) = row.icon { draw_icon(ui, icon, Style::IconL, r.cut_left(16.0).at_left(20.0, 20.0), main); }
    let top = r.y + (r.h - name - help) / 2.0;
    ui.draw_text(row.name, if row.strong { Style::Strong } else { Style::Body }, Rect::new(r.x + row.text_x(), top, text, name), Align::Left, Overflow::Wrap, main);
    ui.draw_text(row.help, Style::Caption, Rect::new(r.x + row.text_x(), top + name, text, help), Align::Left, Overflow::Wrap, second);
    f(ui, r.cut_right(16.0).at_right(width, CONTROL));
}

/// Head of a part that can be folded away. True when it was clicked.
pub fn expander(ui: &mut Ui, id: Id, label: &str, open: bool) -> bool {
    let r = ui.row(40.0);
    let u = ui.node(id, r, Role::Button, label, "");
    ui.checked(open);
    let t = ui.theme;
    if let (Some(fill), Some(c)) = (subtle(t, u), ui.canvas()) { c.fill(r, RADIUS, fill); }
    let color = ink(ui, t.text);
    let inner = r.inset(16.0, 0.0);
    ui.draw_text(label, Style::Body, inner.cut_right(12.0 + 8.0), Align::Left, Overflow::End, color);
    draw_icon(ui, if open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, Style::IconS, inner.at_right(12.0, 12.0), color);
    ui.focus_ring(r, RADIUS, u.focused);
    u.clicked
}

#[derive(Default)]
pub struct Nav<'a> {
    pub icon: char,
    pub name: &'a str,
    pub selected: bool,
    /// Its module is off; the page still opens.
    pub off: bool,
}

/// A page of the main window. Narrower than its text it shows only the icon.
pub fn nav_item(ui: &mut Ui, id: Id, r: Rect, n: &Nav) -> bool {
    let off = if n.off { ui.lang.tr("Off", "Tắt") } else { "" };
    let u = ui.node(id, r, Role::Tab, n.name, off);
    ui.checked(n.selected);
    let t = ui.theme;
    let fill = if u.pressed { Some(t.subtle_press) } else if u.hot || n.selected { Some(t.subtle) } else { None };
    if let Some(c) = ui.canvas() {
        if let Some(fill) = fill { c.fill(r, RADIUS, fill); }
        if n.selected { c.fill(r.at_left(3.0, 16.0), 1.5, t.accent); }
    }
    draw_icon(ui, n.icon, Style::Icon, r.cut_left(12.0).at_left(16.0, 16.0), if n.off { t.text2 } else { t.text });
    let rest = r.cut_left(40.0).cut_right(12.0);
    if rest.w > 0.0 {
        let gap = if n.off { ui.text.measure(off, Style::Caption, f32::INFINITY).0 + 12.0 } else { 0.0 };
        ui.draw_text(n.name, Style::Body, rest.cut_right(gap), Align::Left, Overflow::End, t.text);
        ui.draw_text(off, Style::Caption, rest, Align::Right, Overflow::End, t.text2);
    }
    ui.focus_ring(r, RADIUS, u.focused);
    u.clicked
}

// ---- lists

/// What the user did in a list; the numbers are rows.
#[derive(Default, Debug, PartialEq, Clone, Copy)]
pub struct Listed { pub select: Option<usize>, /** Double click or Enter. */ pub open: Option<usize>, pub delete: Option<usize> }

pub struct List { pub count: usize, pub height: f32, pub selected: Option<usize> }

/// Rows of one height, of which only the visible ones are made. `f` draws a row and hears
/// whether it is lit (hovered or selected).
pub fn virtual_list(ui: &mut Ui, id: Id, r: Rect, name: &str, list: &List, f: &mut dyn FnMut(&mut Ui, usize, Rect, bool)) -> Listed {
    let List { count, height, selected } = *list;
    let u = ui.node(id, r, Role::List, name, "");
    let (t, offset) = (ui.theme, ui.offset(id));
    let mut out = Listed::default();
    ui.clipped(id, r, &mut |ui| {
        for i in visible_rows(offset, r.h, height, count) {
            let row = Rect::new(r.x, r.y - offset + i as f32 * height, r.w, height);
            let item = ui.node(id.at(i), row, Role::ListItem, "", "");
            let chosen = selected == Some(i);
            ui.checked(chosen);
            if (item.hot || chosen) && let Some(c) = ui.canvas() {
                // The list sits in a card: what touches its corners is rounded like them.
                let seen = row.intersect(r);
                let corner = |at_edge| if at_edge { 7.0 } else { 0.0 };
                c.fill(seen, super::canvas::Radius { top: corner(seen.y <= r.y), bottom: corner(seen.bottom() >= r.bottom()) }, t.subtle);
                if chosen && t.high_contrast { c.fill(row.at_left(2.0, height), 0.0, t.accent); }
            }
            if i > 0 { ui.rule(row, t.divider); }
            if item.drag.is_some() { ui.focus(id); }
            if item.drag.is_some() && !chosen { out.select = Some(i); }
            if item.double { out.open = Some(i); }
            f(ui, i, row, item.hot || chosen);
            ui.focus_ring(row, RADIUS, u.focused && chosen);
        }
    });
    ui.focus_ring(r, RADIUS, u.focused && selected.is_none());
    if let Some(k) = u.key { by_key(&mut out, k, selected, count, ((r.h / height) as usize).max(1)); }
    let show = out.select.filter(|_| u.key.is_some()).map(|i| i as f32 * height..(i + 1) as f32 * height);
    ui.scroll_bar(id, r, count as f32 * height, show);
    out
}

fn by_key(out: &mut Listed, k: Key, selected: Option<usize>, count: usize, page: usize) {
    let Some(last) = count.checked_sub(1) else { return };
    let to = |step: isize| Some(selected.map_or(0, |s| s.saturating_add_signed(step).min(last)));
    match k {
        Key::Up => out.select = to(-1),
        Key::Down => out.select = to(1),
        Key::PageUp => out.select = to(-(page as isize)),
        Key::PageDown => out.select = to(page as isize),
        Key::Home => out.select = Some(0),
        Key::End => out.select = Some(last),
        Key::Enter => out.open = selected,
        Key::Delete => out.delete = selected,
        _ => {}
    }
}

// ---- small things

/// Of `done`, from 0 to 1. 100 only at the end; the hundredth makes up for 0.29 * 100 = 28.999998.
pub fn percent(done: f32) -> u8 { (done * 100.0 + 0.01) as u8 }

/// `done` from 0 to 1.
pub fn progress(ui: &mut Ui, r: Rect, name: &str, done: f32) {
    let done = done.clamp(0.0, 1.0);
    let r = r.at_left(r.w, 4.0);
    ui.text_node(r, Role::Progress, name, ui.theme.accent);
    ui.value(format!("{}%", percent(done)));
    ui.tag((r.w * done).to_bits());
    let t = ui.theme;
    if let Some(c) = ui.canvas() {
        c.fill(r, 2.0, t.divider);
        c.fill(Rect { w: r.w * done, ..r }, 2.0, t.accent);
    }
}

const CAP_GAP: f32 = 4.0;
fn cap_width(ui: &Ui, key: &str) -> f32 { (ui.text.measure(key, Style::Caption, f32::INFINITY).0 + 18.0).ceil().max(24.0) }

pub fn key_caps_width(ui: &Ui, keys: &[&str]) -> f32 { keys.iter().map(|k| cap_width(ui, k) + CAP_GAP).sum::<f32>() - CAP_GAP }

/// A shortcut, one box per key, from the left of `r`.
pub fn key_caps(ui: &mut Ui, r: Rect, keys: &[&str]) {
    let t = ui.theme;
    let (edge, text) = (ink(ui, t.strong), ink(ui, t.text));
    let mut rest = r;
    for key in keys {
        let cap = rest.at_left(cap_width(ui, key), 24.0);
        ui.text_node(cap, Role::Text, key, text);
        if let Some(c) = ui.canvas() { c.stroke(cap, RADIUS, 1.0, edge); }
        ui.draw_text(key, Style::Caption, cap, Align::Center, Overflow::End, text);
        rest = rest.cut_left(cap.w + CAP_GAP);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bar { Button, Close }

/// A message above a page. `button` may be empty.
pub fn info_bar(ui: &mut Ui, id: Id, text: &str, button_label: &str, error: bool) -> Option<Bar> {
    let mut out = None;
    let t = ui.theme;
    ui.card(id, &mut |ui| {
        let button_w = if button_label.is_empty() { 0.0 } else { button_width(ui, button_label, None) + 12.0 };
        let width = ui.area.w - 16.0 - 16.0 - 12.0 - 12.0 - button_w - 32.0 - 8.0;
        let h = ui.text.measure(text, Style::Body, width).1;
        let r = ui.row((h + 16.0).max(46.0));
        let (icon, color) = if error { (icon::FAILED, t.danger) } else { (icon::WARNING, t.warning) };
        draw_icon(ui, icon, Style::Icon, r.cut_left(16.0).at_left(16.0, 16.0), color);
        label(ui, r.cut_left(44.0).at_left(width, h), text, Style::Body, Align::Left, Overflow::Wrap, t.text);
        let right = r.cut_right(8.0);
        if !button_label.is_empty() && button(ui, id.at(0), right.cut_right(44.0).at_right(button_w - 12.0, CONTROL), button_label, None, Look::Normal) { out = Some(Bar::Button); }
        if icon_button(ui, id.at(1), right.at_right(32.0, 32.0), icon::CLOSE, ui.lang.tr("Close", "Đóng")) { out = Some(Bar::Close); }
    });
    out
}

/// Two pictures of one image over each other with a divider at `split` (0 to 1) of the box; the answer is where the user
/// moved it. Each has a badge in its lower corner. Without a second picture the first fills the box.
pub fn compare(ui: &mut Ui, id: Id, r: Rect, before: (&Pixels, &str), after: Option<(&Pixels, &str)>, split: f32) -> f32 {
    let size = |p: &Pixels| (p.width() as f32, p.height() as f32);
    let (role, said) = match after { Some(a) => (Role::Slider, format!("{:.0}%; {}; {}", split * 100.0, before.1, a.1)), None => (Role::Image, before.1.to_string()) };
    let u = ui.node(id, r, role, ui.lang.tr("Compare", "So sánh"), &said);
    ui.tag(split.to_bits());
    let t = ui.theme;
    let x = if after.is_some() { r.x + r.w * split } else { r.right() };
    if let Some(c) = ui.canvas() {
        c.image(before.0, fit(size(before.0), r), r.cut_right(r.right() - x));
        if let Some((img, _)) = after {
            c.image(img, fit(size(img), r), r.cut_left(x - r.x));
            const WHITE: Color = Color::new(0xFFFFFF, 100);
            c.fill(Rect::new(x - 1.0, r.y, 2.0, r.h), 0.0, WHITE);
            c.dot(Pt { x, y: r.y + r.h / 2.0 }, 28.0, WHITE);
        }
    }
    // At the edge the handle is partly outside of the pictures.
    if after.is_some() {
        ui.note(Rect::new(x - 15.0, r.y + r.h / 2.0 - 15.0, 30.0, 30.0), split.to_bits());
        draw_icon(ui, icon::FLIP, Style::Icon, Rect::new(x - 8.0, r.y + r.h / 2.0 - 8.0, 16.0, 16.0), Color::new(0, 100));
    }
    let room = r.w / 2.0 - 16.0;
    for (text, left) in [(before.1, true), (after.map_or("", |a| a.1), false)] {
        if text.is_empty() { continue; }
        let w = (ui.text.measure(text, Style::Caption, f32::INFINITY).0 + 16.0).min(room);
        let line = Rect::new(r.x + 8.0, r.bottom() - 8.0 - 24.0, r.w - 16.0, 24.0);
        let badge = if left { line.at_left(w, 24.0) } else { line.at_right(w, 24.0) };
        if let Some(c) = ui.canvas() { c.fill(badge, RADIUS, t.popup); }
        ui.draw_text(text, Style::Caption, badge.inset(8.0, 0.0), Align::Left, Overflow::End, t.text);
    }
    ui.focus_ring(r, RADIUS, u.focused);
    match (u.drag, u.key) {
        (Some(p), _) => ((p.x - r.x) / r.w).clamp(0.0, 1.0),
        (_, Some(k)) => Range { min: 0.0, max: 1.0, step: 0.02 }.by_key(split, k),
        _ => split,
    }
}

/// The largest box of the picture's shape in the middle of `r`; never larger than the picture.
fn fit((w, h): (f32, f32), r: Rect) -> Rect {
    let s = (r.w / w).min(r.h / h).min(1.0);
    let (w, h) = (w * s, h * s);
    Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{core::{Env, Event, UiState}, i18n::Lang, text::TextEngine, theme};

    const DELAY: Range = Range { min: 0.2, max: 2.0, step: 0.05 };
    const BOX: Rect = Rect::new(100.0, 0.0, 160.0, 32.0);

    #[test]
    fn the_slider_maps_its_ends_and_steps() {
        assert_eq!(DELAY.at_x(0.0, BOX), 0.2);
        assert_eq!(DELAY.at_x(999.0, BOX), 2.0);
        assert_eq!(DELAY.to_x(0.2, BOX), 109.0);
        assert_eq!(DELAY.to_x(2.0, BOX), 251.0);
        for i in 0..=36 {
            let v = DELAY.snap(0.2 + i as f32 * 0.05);
            assert!((DELAY.at_x(DELAY.to_x(v, BOX), BOX) - v).abs() < 1e-4, "{v}");
        }
        assert!((DELAY.by_key(1.0, Key::Right) - 1.05).abs() < 1e-4);
        assert_eq!(DELAY.by_key(2.0, Key::Up), 2.0);
        assert_eq!(DELAY.by_key(1.0, Key::Home), 0.2);
        assert!((DELAY.by_key(1.0, Key::PageDown) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn list_keys_stay_in_the_list() {
        let go = |k, s, n| { let mut l = Listed::default(); by_key(&mut l, k, s, n, 5); l };
        assert_eq!(go(Key::Down, None, 3).select, Some(0));
        assert_eq!(go(Key::Down, Some(2), 3).select, Some(2));
        assert_eq!(go(Key::Up, Some(0), 3).select, Some(0));
        assert_eq!(go(Key::PageDown, Some(1), 20).select, Some(6));
        assert_eq!(go(Key::End, None, 20).select, Some(19));
        assert_eq!(go(Key::Enter, Some(4), 20).open, Some(4));
        assert_eq!(go(Key::Delete, Some(4), 20).delete, Some(4));
        assert_eq!(go(Key::Down, None, 0), Listed::default());
    }

    #[test]
    fn a_picture_keeps_its_shape_and_is_not_enlarged() {
        assert_eq!(fit((400.0, 100.0), Rect::new(0.0, 0.0, 200.0, 200.0)), Rect::new(0.0, 75.0, 200.0, 50.0));
        assert_eq!(fit((10.0, 10.0), Rect::new(0.0, 0.0, 200.0, 100.0)), Rect::new(95.0, 45.0, 10.0, 10.0));
    }

    /// Runs `view` in a 400 x 300 window and hands every event to it.
    fn play(events: &[Event], view: &mut dyn FnMut(&mut Ui)) -> (UiState, Vec<Vec<Rect>>) {
        let text = TextEngine::new().unwrap();
        let env = Env { text: &text, theme: &theme::DARK, lang: Lang::En, scale: 1.0 };
        let mut s = UiState::default();
        s.handle(env, (400.0, 300.0), Event::None, view);
        let dirty = events.iter().map(|e| s.handle(env, (400.0, 300.0), *e, view)).collect();
        (s, dirty)
    }
    fn at(x: f32, y: f32) -> Pt { Pt { x, y } }

    #[test]
    fn a_click_flips_the_switch_and_repaints_only_it() {
        let mut on = false;
        let (s, dirty) = play(&[Event::Move(at(20.0, 10.0)), Event::Move(at(21.0, 10.0)), Event::Down(at(21.0, 10.0)), Event::Up(at(21.0, 10.0))], &mut |ui| {
            if switch(ui, Id::new("a"), Rect::new(10.0, 6.0, 40.0, 20.0), "A", on) { on = !on; }
            switch(ui, Id::new("b"), Rect::new(10.0, 60.0, 40.0, 20.0), "B", false);
        });
        let a = Rect::new(6.0, 2.0, 48.0, 28.0);
        assert_eq!(dirty, [vec![a], vec![], vec![a], vec![a]]);
        assert_eq!(s.nodes()[0].checked, Some(true), "the list shows the state after the click");
        assert!(on);
    }

    #[test]
    fn segments_take_arrows_and_stay_where_they_are() {
        let (mut chosen, mut widths) = (0, Vec::new());
        let (s, _) = play(&[Event::Key(Key::Tab), Event::Key(Key::Right), Event::Key(Key::Right), Event::Key(Key::Right)], &mut |ui| {
            if let Some(i) = segmented(ui, Id::new("s"), Rect::new(0.0, 0.0, 304.0, 32.0), "S", &["Balanced", "Smallest", "Target size"], chosen) { chosen = i; }
        });
        assert_eq!(chosen, 2);
        widths.extend(s.nodes()[1..].iter().map(|n| n.rect.w));
        assert!((widths.iter().sum::<f32>() - 304.0).abs() < 0.1);
    }

    #[test]
    fn a_slider_reports_each_move_and_one_end() {
        let (mut value, mut done) = (0.0, 0);
        play(&[Event::Down(at(50.0, 10.0)), Event::Move(at(100.0, 200.0)), Event::Up(at(100.0, 200.0)), Event::Move(at(20.0, 10.0))], &mut |ui| {
            let s = slider(ui, Id::new("q"), Rect::new(0.0, 0.0, 118.0, 32.0), "Q", "", Range { min: 0.0, max: 100.0, step: 1.0 }, value);
            value = s.value;
            done += s.done as u32;
        });
        assert_eq!((value, done), (91.0, 1));
    }

    #[test]
    fn the_divider_of_two_pictures_follows_the_pointer_and_the_keys() {
        let pixels = Pixels::new(4, 4, vec![0; 64]).unwrap();
        let (mut split, mut seen) = (0.5, vec![0.5]);
        play(&[Event::Down(at(150.0, 50.0)), Event::Move(at(40.0, 250.0)), Event::Move(at(-30.0, 50.0)), Event::Up(at(100.0, 50.0)), Event::Move(at(180.0, 50.0)), Event::Key(Key::Right)], &mut |ui| {
            split = compare(ui, Id::new("c"), Rect::new(0.0, 0.0, 200.0, 100.0), (&pixels, ""), Some((&pixels, "")), split);
            if seen.last() != Some(&split) { seen.push(split); }
        });
        assert_eq!(seen, [0.5, 0.75, 0.2, 0.0, 0.02], "neither the release nor a pointer without a button moves it");
        let (s, _) = play(&[Event::Key(Key::Tab), Event::Key(Key::Right)], &mut |ui| split = compare(ui, Id::new("c"), Rect::new(0.0, 0.0, 200.0, 100.0), (&pixels, "Original"), Some((&pixels, "Result")), split));
        assert_eq!(s.nodes()[0].value, "4%; Original; Result", "a screen reader hears where it is");
    }

    #[test]
    fn a_list_of_ten_thousand_makes_only_what_shows() {
        let mut selected = None;
        let mut opened = None;
        let list = Id::new("list");
        let (s, dirty) = play(&[Event::Down(at(10.0, 60.0)), Event::Up(at(10.0, 60.0)), Event::Key(Key::End), Event::Key(Key::Up), Event::Key(Key::Enter), Event::Scroll(at(10.0, 60.0), -96.0)], &mut |ui| {
            let l = virtual_list(ui, list, Rect::new(0.0, 0.0, 300.0, 200.0), "L", &List { count: 10_000, height: 48.0, selected }, &mut |_, _, _, _| {});
            selected = l.select.or(selected);
            opened = l.open.or(opened);
        });
        assert_eq!((selected, opened), (Some(9_998), Some(9_998)));
        assert!(s.nodes().len() <= 8, "{}", s.nodes().len());
        assert_eq!(dirty[0], [Rect::new(0.0, 48.0, 300.0, 48.0)], "one row for a click");
        assert!(!dirty[5].is_empty());
    }

    #[test]
    fn dragging_the_thumb_reaches_the_end_and_keeps_its_hold() {
        let mut selected = None;
        let mut first = Vec::new();
        // The strip is 288..300; the thumb starts at y 4 and is 32 high.
        let events = [Event::Down(at(295.0, 14.0)), Event::Move(at(295.0, 14.0)), Event::Move(at(295.0, 900.0)), Event::Up(at(295.0, 900.0)), Event::Move(at(295.0, 20.0))];
        play(&events, &mut |ui| {
            first.push(usize::MAX);
            let at = first.len() - 1;
            let l = virtual_list(ui, Id::new("l"), Rect::new(0.0, 0.0, 300.0, 200.0), "L", &List { count: 1000, height: 48.0, selected }, &mut |_, i, _, _| first[at] = first[at].min(i));
            selected = l.select.or(selected);
        });
        assert_eq!((first[1], *first.last().unwrap(), selected), (0, 995, None));
    }

    #[test]
    fn enter_presses_the_main_button_and_a_disabled_one_never() {
        let mut hits = 0;
        play(&[Event::Key(Key::Enter), Event::Key(Key::Enter)], &mut |ui| hits += button(ui, Id::new("ok"), BOX, "OK", None, Look::Accent) as u32);
        assert_eq!(hits, 2);
        play(&[Event::Key(Key::Enter), Event::Down(at(110.0, 5.0)), Event::Up(at(110.0, 5.0))], &mut |ui| {
            ui.enabled(false, &mut |ui| hits += button(ui, Id::new("ok"), BOX, "OK", None, Look::Accent) as u32);
        });
        assert_eq!(hits, 2);
    }

    #[test]
    fn layout_puts_things_below_and_beside_each_other() {
        let mut seen = Vec::new();
        let (s, _) = play(&[], &mut |ui| {
            seen.clear();
            seen.push(ui.row(40.0));
            ui.columns(&[0.0, 100.0], 20.0, &mut |ui, i| seen.push(ui.row(if i == 0 { 30.0 } else { 50.0 })));
            seen.push(ui.row(10.0));
            ui.card(Id::new("card"), &mut |ui| { ui.row(20.0); });
            seen.push(ui.row(10.0));
        });
        let r = Rect::new;
        assert_eq!(seen, [r(0.0, 0.0, 400.0, 40.0), r(0.0, 40.0, 280.0, 30.0), r(300.0, 40.0, 100.0, 50.0), r(0.0, 90.0, 400.0, 10.0), r(0.0, 122.0, 400.0, 10.0)]);
        assert_eq!(s.nodes()[0].rect, r(0.0, 100.0, 400.0, 22.0), "a card is as high as what is on it");
    }

    #[test]
    fn a_row_grows_with_its_help() {
        let (s, _) = play(&[], &mut |ui| {
            for help in ["", "short", &"long words ".repeat(30)] { setting_row(ui, Id::new(help), &Row { name: "Name", help, ..Row::default() }, 100.0, &mut |_, _| {}); }
        });
        let h: Vec<_> = s.nodes().iter().map(|n| n.rect.h).collect();
        assert!(h[0] == 64.0 && h[1] == 64.0 && h[2] > 100.0, "{h:?}");
    }

    #[test]
    fn a_scrolled_area_hides_and_does_not_answer_what_is_outside() {
        let mut hits = 0;
        let (s, _) = play(&[Event::Scroll(at(5.0, 5.0), 40.0), Event::Down(at(5.0, 120.0)), Event::Up(at(5.0, 120.0)), Event::Down(at(5.0, 5.0)), Event::Up(at(5.0, 5.0))], &mut |ui| {
            ui.scroll(Id::new("s"), Rect::new(0.0, 0.0, 200.0, 100.0), &mut |ui| for i in 0..10 {
                let r = ui.row(40.0);
                if button(ui, Id::new("b").at(i), r, "B", None, Look::Normal) { hits += i; }
            });
        });
        assert_eq!(hits, 1, "row 1 is at the top now");
        assert!(s.nodes()[0].shown.is_empty());
        assert_eq!(s.nodes()[3].shown.h, 20.0);
    }
}
