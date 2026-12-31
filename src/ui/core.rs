//! One pass over a window's widgets per message. Without a canvas the pass answers an event and lists what is on
//! screen; the difference to the last list says what to repaint. With a canvas the same function draws. Focus, keyboard,
//! hit test and scrolling live here, so no widget has its own.
use super::{canvas::{Canvas, Color, Pt, Radius, Rect}, i18n::Lang, text::{Align, Overflow, Style, TextEngine}, theme::Theme};
use std::{hash::{DefaultHasher, Hash, Hasher}, ops::Range};

/// Names a widget from pass to pass.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Id(pub(super) u64);

impl Id {
    pub const fn new(key: &str) -> Self {
        // FNV-1a, because the standard hashers are not const.
        let (key, mut h, mut i) = (key.as_bytes(), 0xCBF2_9CE4_8422_2325_u64, 0);
        while i < key.len() { h = (h ^ key[i] as u64).wrapping_mul(0x100_0000_01B3); i += 1; }
        Self(h)
    }
    /// The `i`th part or item of this one.
    pub const fn at(self, i: usize) -> Self { Self((self.0 ^ (i as u64 + 1)).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29)) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key { Tab, BackTab, Enter, Space, Escape, Left, Right, Up, Down, Home, End, PageUp, PageDown, Delete }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    None,
    Move(Pt),
    Down(Pt),
    Up(Pt),
    /// The second press of a double click.
    Double(Pt),
    /// DIPs the content moves up.
    Scroll(Pt, f32),
    Key(Key),
    /// The pointer left the window.
    Leave,
    /// The mouse was taken away while its button was down.
    Cancel,
    /// A screen reader presses the node or moves the focus to it.
    Press(Id),
    Focus(Id),
    /// Item taken from the menu that `Ui::menu` asked for.
    Picked(Id, usize),
    /// Enter ended the text box, after `Edited`. The view may take it as a free key.
    Enter,
    /// The text box of `Ui::edit` is gone; true when its text counts (then it is in `UiState::typed`).
    Edited(Id, bool),
}

/// Something only the window can do, after the pass.
#[derive(Debug, PartialEq)]
pub enum Ask {
    Menu { id: Id, at: Rect, items: Vec<String>, chosen: usize },
    Edit { id: Id, at: Rect, text: String },
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Role { Text, Heading, Image, Group, Progress, Button, Switch, CheckBox, Radio, Choice, Slider, Field, Tab, List, ListItem, /** Only for the pointer, such as a scroll bar. */ Thumb }

impl Role {
    pub(super) fn takes_focus(self) -> bool { matches!(self, Self::Button | Self::Switch | Self::CheckBox | Self::Radio | Self::Choice | Self::Slider | Self::Field | Self::Tab | Self::List) }
    pub(super) fn takes_pointer(self) -> bool { self.takes_focus() || matches!(self, Self::ListItem | Self::Thumb) }
    /// Space and Enter do what a click does.
    fn is_pressed_by_key(self) -> bool { !matches!(self, Self::Slider | Self::List) && self.takes_focus() }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Node {
    pub id: Id,
    pub rect: Rect,
    /// The part that is not scrolled away.
    pub shown: Rect,
    pub role: Role,
    pub name: String,
    pub value: String,
    pub checked: Option<bool>,
    pub enabled: bool,
    /// Tab goes to one node of a group, arrow keys to the others.
    group: Option<Id>,
    /// The scroll area it is in.
    area: Option<Id>,
    /// Of everything that changes how it looks.
    hash: u64,
}

/// A scroll area or a list.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Area { id: Id, view: Rect, content: f32, offset: f32 }

/// What survives between passes; one per window.
#[derive(Default)]
pub struct UiState {
    focus: Option<Id>,
    /// Only after a key was used.
    show_focus: bool,
    pointer: Option<Pt>,
    /// The node under the pointer while no mouse button is down.
    hot: Option<Id>,
    pressed: Option<Id>,
    /// The pointer is still on the pressed node.
    armed: bool,
    /// From the top of a scroll thumb to where it was taken.
    grab: Option<f32>,
    pub(super) ask: Option<Ask>,
    /// The field with the text box over it.
    editing: Option<Id>,
    /// What was typed, until the field takes it.
    pub(super) typed: String,
    /// Tooltip of the node under the pointer.
    pub(super) tip: Option<(Id, Rect, String)>,
    /// Height the view took; a dialog or notice becomes that high.
    pub(super) height: f32,
    nodes: Vec<Node>,
    /// Where text and lines without a node are, and a hash of how they look.
    drawn: Vec<(Rect, u64)>,
    areas: Vec<Area>,
}

/// Who gets the event of this pass.
#[derive(Default, Debug, PartialEq, Clone, Copy)]
struct Routed {
    clicked: Option<Id>,
    double: Option<Id>,
    drag: Option<(Id, Pt)>,
    released: Option<Id>,
    key: Option<(Id, Key)>,
    /// Focus came here with an arrow key.
    entered: Option<Id>,
    /// A key no node wants: Enter for the main button, Esc for the window.
    free: Option<Key>,
    picked: Option<(Id, usize)>,
    edited: Option<Id>,
}

/// How a widget was used in this pass, and how it looks.
#[derive(Default, Debug, Clone, Copy)]
pub struct Response {
    pub clicked: bool,
    pub double: bool,
    /// Pointer position while the button is down on it.
    pub drag: Option<Pt>,
    pub released: bool,
    pub key: Option<Key>,
    pub entered: bool,
    pub hot: bool,
    pub pressed: bool,
    /// Has the focus and shows it.
    pub focused: bool,
}

/// What every pass needs and none changes.
#[derive(Clone, Copy)]
pub struct Env<'a> { pub text: &'a TextEngine, pub theme: &'a Theme, pub lang: Lang, /** Pixels for one DIP. */ pub scale: f32 }

pub struct Ui<'a> {
    pub text: &'a TextEngine,
    pub theme: &'a Theme,
    pub lang: Lang,
    pub scale: f32,
    /// Where widgets go; `row` takes from its top.
    pub area: Rect,
    canvas: Option<Canvas<'a>>,
    state: &'a mut UiState,
    routed: Routed,
    nodes: Vec<Node>,
    drawn: Vec<(Rect, u64)>,
    areas: Vec<Area>,
    clip: Rect,
    enabled: bool,
    group: Option<Id>,
    scroll: Option<Id>,
    /// Where the content of the card begins; no divider there.
    card_top: f32,
    /// Something happened, so the app may have changed what it shows.
    used: bool,
}

/// Finds the rectangles to repaint: of nodes that came, went, moved or look different.
pub fn changed(old: &[Node], new: &[Node]) -> Vec<Rect> {
    fn same(a: &Node, b: &Node) -> bool { a.hash == b.hash && a.id == b.id && a.shown == b.shown }
    // Most of the list is as before, so only the part between equal ends is compared.
    let head = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| same(a, b)).count();
    let (old, new) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    let missing = |here: &'_ [Node], there: &[Node], out: &mut Vec<Rect>| {
        for n in here.iter().filter(|n| !n.shown.is_empty() && !there.iter().any(|o| same(n, o))) {
            if !out.contains(&n.shown) { out.push(n.shown); }
        }
    };
    let mut out = Vec::new();
    missing(old, new, &mut out);
    missing(new, old, &mut out);
    out
}

/// The same for text that no node carries, such as the icon of a row: adds what `out` does not have yet.
fn changed_drawn(old: &[(Rect, u64)], new: &[(Rect, u64)], out: &mut Vec<Rect>) {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    for (here, there) in [(old, new), (new, old)] {
        for t in here.iter().filter(|t| !there.contains(t)) {
            if !out.iter().any(|o| o.intersect(t.0) == t.0) { out.push(t.0); }
        }
    }
}

/// The node Tab goes to from `from`; past the last one it starts again.
fn next_focus(nodes: &[Node], from: Option<Id>, back: bool) -> Option<Id> {
    let at = nodes.iter().position(|n| Some(n.id) == from);
    let group = at.and_then(|i| nodes[i].group);
    // One stop per group: its chosen node, or its first when none is chosen.
    let is_stop = |n: &Node| {
        let first = |g| nodes.iter().find(|m| m.group == Some(g) && m.enabled && m.checked == Some(true)).or_else(|| nodes.iter().find(|m| m.group == Some(g) && m.enabled));
        n.role.takes_focus() && n.enabled && n.group.is_none_or(|g| Some(g) != group && first(g).is_some_and(|m| m.id == n.id))
    };
    let count = nodes.len();
    let start = at.unwrap_or(if back { 0 } else { count.saturating_sub(1) });
    (1..=count).map(|k| &nodes[if back { start + count - k } else { start + k } % count]).find(|n| is_stop(n)).map(|n| n.id).or(from.filter(|_| at.is_some()))
}

/// The neighbour of `from` in its group. Stops at the ends.
fn next_in_group(nodes: &[Node], from: Id, back: bool) -> Option<Id> {
    let at = nodes.iter().position(|n| n.id == from)?;
    let group = nodes[at].group?;
    let fits = |n: &&Node| n.group == Some(group) && n.enabled && n.role.takes_focus();
    let to = if back { nodes[..at].iter().rev().find(fits) } else { nodes[at + 1..].iter().find(fits) };
    to.map(|n| n.id)
}

/// Rows of `height` that show in a view of `view` when `offset` is scrolled away.
pub fn visible_rows(offset: f32, view: f32, height: f32, count: usize) -> Range<usize> {
    let first = (offset / height) as usize;
    let end = ((offset + view) / height).ceil() as usize;
    first.min(count)..end.min(count)
}

/// The offset closest to `offset` that shows `top..bottom` of the content.
fn reveal(offset: f32, view: f32, top: f32, bottom: f32) -> f32 { offset.max(bottom - view).min(top) }

const THUMB_MIN: f32 = 32.0;
/// Free above and below the track, so the thumb stays out of the round corners of a card.
const TRACK_END: f32 = 4.0;

/// Top and height of the thumb in the track of a scroll area; `None` when all fits.
fn thumb(a: &Area) -> Option<(f32, f32)> {
    let hidden = a.content - a.view.h;
    if hidden <= 0.0 { return None; }
    let track = a.view.inset(0.0, TRACK_END);
    let height = (track.h * a.view.h / a.content).max(THUMB_MIN).min(track.h);
    Some((track.y + (track.h - height) * a.offset / hidden, height))
}

impl UiState {
    /// Lets the window answer `event`; the result is what to repaint. After a widget was used the view runs again,
    /// because the app may show something else now.
    pub fn handle(&mut self, env: Env, size: (f32, f32), event: Event, view: &mut dyn FnMut(&mut Ui)) -> Vec<Rect> {
        let mut routed = self.route(event);
        let mut old = None;
        // A third pass is only needed when the second one moved something under the pointer; more would be a loop.
        for _ in 0..3 {
            self.tip = None;
            let mut ui = Ui::new(env, size, self, None);
            ui.routed = routed;
            view(&mut ui);
            let (used, nodes, drawn, areas, height) = (ui.used, ui.nodes, ui.drawn, ui.areas, ui.area.y);
            self.height = height;
            let before = (std::mem::replace(&mut self.nodes, nodes), std::mem::replace(&mut self.drawn, drawn));
            old.get_or_insert(before);
            self.areas = areas;
            let hot = self.hot;
            self.light();
            if !used && hot == self.hot { break; }
            routed = Routed::default();
        }
        let (nodes, drawn) = old.unwrap_or_default();
        let mut out = changed(&nodes, &self.nodes);
        changed_drawn(&drawn, &self.drawn, &mut out);
        out
    }

    /// Draws what the last `handle` found.
    pub fn draw(&mut self, env: Env, size: (f32, f32), canvas: Canvas, view: &mut dyn FnMut(&mut Ui)) {
        view(&mut Ui::new(env, size, self, Some(canvas)));
    }

    /// What is on screen, for UI Automation.
    pub fn nodes(&self) -> &[Node] { &self.nodes }
    pub fn focused(&self) -> Option<Id> { self.focus }
    /// The text field that has the focus.
    pub fn focused_field(&self) -> Option<Id> { self.nodes.iter().find(|n| Some(n.id) == self.focus && n.role == Role::Field).map(|n| n.id) }

    /// Puts the looks of three nodes on screen at once, for a picture.
    #[cfg(debug_assertions)]
    pub(super) fn pose(&mut self, hot: Id, pressed: Id, focus: Id) {
        (self.hot, self.pressed, self.armed) = (Some(hot), Some(pressed), true);
        (self.focus, self.show_focus, self.editing) = (Some(focus), true, Some(focus));
    }

    fn hit(&self, p: Pt) -> Option<&Node> {
        // The last one drawn lies on top. A disabled one still covers what is under it.
        self.nodes.iter().rev().find(|n| n.role.takes_pointer() && n.shown.contains(p)).filter(|n| n.enabled)
    }

    fn light(&mut self) {
        let under = self.pointer.and_then(|p| self.hit(p)).map(|n| n.id);
        self.armed = self.pressed.is_some() && under == self.pressed;
        self.hot = if self.pressed.is_some() { None } else { under };
    }

    fn route(&mut self, event: Event) -> Routed {
        let mut r = Routed::default();
        match event {
            Event::None => {}
            Event::Move(p) => {
                self.pointer = Some(p);
                r.drag = self.pressed.map(|id| (id, p));
            }
            Event::Down(p) | Event::Double(p) => {
                (self.pointer, self.show_focus) = (Some(p), false);
                let hit = self.hit(p).map(|n| (n.id, n.role));
                self.pressed = hit.map(|h| h.0);
                if let Some((id, role)) = hit {
                    r.drag = Some((id, p));
                    if matches!(event, Event::Double(_)) { r.double = Some(id); }
                    if role.takes_focus() { self.focus = Some(id); }
                }
            }
            Event::Up(p) => {
                self.pointer = Some(p);
                r.released = self.pressed.take();
                r.clicked = self.hit(p).map(|n| n.id).filter(|id| Some(*id) == r.released);
            }
            Event::Scroll(p, by) => {
                self.pointer = Some(p);
                if let Some(a) = self.areas.iter_mut().rev().find(|a| a.view.contains(p) && a.content > a.view.h) {
                    a.offset = (a.offset + by).clamp(0.0, a.content - a.view.h);
                }
            }
            Event::Leave => self.pointer = None,
            Event::Cancel => r.released = self.pressed.take(),
            Event::Press(id) => r.clicked = Some(id),
            Event::Focus(id) => self.focus_on(id),
            Event::Picked(id, i) => r.picked = Some((id, i)),
            Event::Edited(id, taken) => {
                self.editing = None;
                r.edited = taken.then_some(id);
            }
            Event::Enter => r.free = Some(Key::Enter),
            Event::Key(k) => self.route_key(k, &mut r),
        }
        self.light();
        r
    }

    fn route_key(&mut self, k: Key, r: &mut Routed) {
        self.show_focus = true;
        if matches!(k, Key::Tab | Key::BackTab) {
            if let Some(id) = next_focus(&self.nodes, self.focus, k == Key::BackTab) {
                self.focus_on(id);
                // A text box is ready for typing as soon as it is reached.
                r.clicked = self.nodes.iter().find(|n| n.id == id && n.role == Role::Field).map(|n| n.id);
            }
            return;
        }
        let Some(n) = self.nodes.iter().find(|n| Some(n.id) == self.focus && n.enabled) else { r.free = Some(k); return };
        let id = n.id;
        match (n.role, k) {
            (role, Key::Space | Key::Enter) if role.is_pressed_by_key() => r.clicked = Some(id),
            (_, Key::Left | Key::Up | Key::Right | Key::Down) if n.group.is_some() => {
                r.entered = next_in_group(&self.nodes, id, matches!(k, Key::Left | Key::Up));
                if let Some(id) = r.entered { self.focus_on(id); }
            }
            (Role::Slider, Key::Left | Key::Up | Key::Right | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown) => r.key = Some((id, k)),
            (Role::List, Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::Enter | Key::Delete) => r.key = Some((id, k)),
            _ => r.free = Some(k),
        }
    }

    fn focus_on(&mut self, id: Id) {
        self.focus = Some(id);
        let Some(n) = self.nodes.iter().find(|n| n.id == id) else { return };
        if let Some(a) = self.areas.iter_mut().find(|a| Some(a.id) == n.area) {
            let top = n.rect.y - a.view.y + a.offset;
            a.offset = reveal(a.offset, a.view.h, top, top + n.rect.h).clamp(0.0, (a.content - a.view.h).max(0.0));
        }
    }
}

impl<'a> Ui<'a> {
    fn new(env: Env<'a>, size: (f32, f32), state: &'a mut UiState, canvas: Option<Canvas<'a>>) -> Self {
        let area = Rect::new(0.0, 0.0, size.0, size.1);
        let nodes = Vec::with_capacity(if canvas.is_none() { state.nodes.len() } else { 0 });
        Self {
            text: env.text, theme: env.theme, lang: env.lang, scale: env.scale, area, canvas, state, routed: Routed::default(), nodes, drawn: Vec::new(), areas: Vec::new(), clip: area,
            enabled: true, group: None, scroll: None, card_top: 0.0, used: false,
        }
    }

    /// There only while drawing.
    pub fn canvas(&mut self) -> Option<&mut Canvas<'a>> { self.canvas.as_mut() }
    pub fn is_enabled(&self) -> bool { self.enabled }

    /// The base of every widget: records the node and tells how it was used in this pass.
    pub fn node(&mut self, id: Id, r: Rect, role: Role, name: &str, value: &str) -> Response {
        let (s, on, me) = (&*self.state, self.enabled, Some(id));
        let shown = r.intersect(self.clip);
        let pressed = on && s.pressed == me && s.armed;
        // A row stays lit while the pointer is on a button in it.
        let hot = on && (pressed || if role == Role::ListItem { s.pointer.is_some_and(|p| shown.contains(p)) } else { s.hot == me });
        let mut out = Response { hot, pressed, focused: on && s.show_focus && s.focus == me, ..Response::default() };
        if self.canvas.is_some() { return out; }
        if on {
            let q = &self.routed;
            out.clicked = q.clicked == me;
            out.double = q.double == me;
            out.released = q.released == me;
            out.entered = q.entered == me;
            out.drag = q.drag.filter(|d| d.0 == id).map(|d| d.1);
            out.key = q.key.filter(|k| k.0 == id).map(|k| k.1);
            self.used |= out.clicked || out.double || out.released || out.entered || out.drag.is_some() || out.key.is_some();
        }
        let mut h = DefaultHasher::new();
        (name, value, role, on, hot, pressed, out.focused).hash(&mut h);
        self.nodes.push(Node { id, rect: r, shown, role, name: name.into(), value: value.into(), checked: None, enabled: on, group: self.group, area: self.scroll, hash: h.finish() });
        out
    }

    /// Adds something visible to the node just made, so that a change of it is repainted.
    pub fn tag(&mut self, look: impl Hash) {
        let Some(n) = self.nodes.last_mut() else { return };
        let mut h = DefaultHasher::new();
        (n.hash, look).hash(&mut h);
        n.hash = h.finish();
    }

    /// The same for on and off, which UI Automation reads too.
    pub fn checked(&mut self, on: bool) {
        if let Some(n) = self.nodes.last_mut() { n.checked = Some(on); }
        self.tag(on);
    }

    /// True once when `k` was pressed and the focused widget has no use for it.
    pub fn take_key(&mut self, k: Key) -> bool {
        let mine = self.enabled && self.routed.free == Some(k);
        if mine { self.routed.free = None; self.used = true; }
        mine
    }

    pub fn focus(&mut self, id: Id) { self.state.focus = Some(id); }
    /// Has the focus and shows it.
    pub fn is_focused(&self, id: Id) -> bool { self.state.show_focus && self.state.focus == Some(id) }

    /// Closes the window after this pass.
    pub fn close(&mut self) { self.state.ask = Some(Ask::Close); }

    /// Opens a native menu beside `at` after this pass; `picked` has the answer in a later one.
    pub fn menu(&mut self, id: Id, at: Rect, items: &[&str], chosen: usize) {
        self.state.ask = Some(Ask::Menu { id, at, items: items.iter().map(|s| s.to_string()).collect(), chosen });
    }
    pub fn picked(&mut self, id: Id) -> Option<usize> {
        let i = self.routed.picked.filter(|p| p.0 == id)?.1;
        self.used = true;
        Some(i)
    }

    /// Puts a native text box over `at` after this pass; `edited` has the new text in a later one.
    pub fn edit(&mut self, id: Id, at: Rect, text: &str) {
        self.state.editing = Some(id);
        self.state.ask = Some(Ask::Edit { id, at, text: text.into() });
    }
    pub fn is_editing(&self, id: Id) -> bool { self.state.editing == Some(id) }
    pub fn edited(&mut self, id: Id) -> Option<String> {
        if self.routed.edited != Some(id) { return None; }
        self.used = true;
        Some(std::mem::take(&mut self.state.typed))
    }

    /// Shows `text` when the pointer rests on the node just made.
    pub fn tip(&mut self, text: &str) {
        if let Some(n) = self.nodes.last().filter(|n| self.state.hot == Some(n.id)) { self.state.tip = Some((n.id, n.shown, text.into())); }
    }

    /// Two lines inside the edge of `r` when the widget shows the focus.
    pub fn focus_ring(&mut self, r: Rect, radius: impl Into<Radius>, on: bool) {
        if !on { return; }
        let (out, inside, radius) = (self.theme.focus, self.theme.focus_in, radius.into());
        let less = |r: f32| (r - 2.0).max(0.0);
        if let Some(c) = &mut self.canvas {
            c.stroke(r, radius, 2.0, out);
            c.stroke(r.inset(2.0, 2.0), Radius { top: less(radius.top), bottom: less(radius.bottom) }, 1.0, inside);
        }
    }

    /// What the last node says besides its name.
    pub fn value(&mut self, value: String) { if let Some(n) = self.nodes.last_mut() { n.value = value; } }

    /// Something to read that takes no input.
    pub fn text_node(&mut self, r: Rect, role: Role, s: &str, color: Color) {
        const TEXT: Id = Id::new("text");
        self.node(TEXT.at(self.nodes.len()), r, role, s, "");
        self.tag(color);
    }

    /// Something without a node is visible here and looks so: a change is painted again.
    pub fn note(&mut self, r: Rect, look: impl Hash) {
        let shown = r.intersect(self.clip);
        if self.canvas.is_some() || shown.is_empty() { return; }
        let mut h = DefaultHasher::new();
        look.hash(&mut h);
        self.drawn.push((shown, h.finish()));
    }

    /// Text without a node of its own. A change of it is painted again, whatever the nodes around it say.
    pub fn draw_text(&mut self, s: &str, style: Style, r: Rect, align: Align, overflow: Overflow, c: Color) {
        if let Some(canvas) = &mut self.canvas { return canvas.text(s, style, r, align, overflow, c); }
        self.note(r, (s, style as u8, c));
    }

    // ---- layout

    /// Takes a row off the top of the area.
    pub fn row(&mut self, h: f32) -> Rect {
        let r = Rect { h, ..self.area };
        self.space(h);
        r
    }
    pub fn space(&mut self, h: f32) { (self.area.y, self.area.h) = (self.area.y + h, self.area.h - h); }

    /// Runs `f` with `r` as its area; the answer is how much height it used.
    pub fn within(&mut self, r: Rect, f: &mut dyn FnMut(&mut Ui<'a>)) -> f32 {
        let old = std::mem::replace(&mut self.area, r);
        f(self);
        let used = self.area.y - r.y;
        self.area = old;
        used
    }

    /// Columns side by side, as high as the highest. A width of 0 takes what the others leave.
    pub fn columns(&mut self, widths: &[f32], gap: f32, f: &mut dyn FnMut(&mut Ui<'a>, usize)) {
        let fixed = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
        let share = (self.area.w - fixed).max(0.0) / widths.iter().filter(|w| **w == 0.0).count().max(1) as f32;
        let (mut x, mut h) = (self.area.x, 0.0_f32);
        for (i, &w) in widths.iter().enumerate() {
            let w = if w == 0.0 { share } else { w };
            h = h.max(self.within(Rect { x, w, ..self.area }, &mut |ui| f(ui, i)));
            x += w + gap;
        }
        self.space(h);
    }

    pub fn enabled(&mut self, on: bool, f: &mut dyn FnMut(&mut Ui<'a>)) {
        let old = self.enabled;
        self.enabled = old && on;
        f(self);
        self.enabled = old;
    }

    /// Nodes made in `f` are one stop for Tab.
    pub fn group(&mut self, id: Id, f: &mut dyn FnMut(&mut Ui<'a>)) {
        let old = self.group.replace(id);
        f(self);
        self.group = old;
    }

    /// Rounded surface behind what `f` puts on it.
    pub fn card(&mut self, id: Id, f: &mut dyn FnMut(&mut Ui<'a>)) {
        let top = self.area;
        // While drawing, the height is known from the pass before.
        let height = self.state.nodes.iter().find(|n| n.id == id).map_or(0.0, |n| n.rect.h);
        let r = Rect { h: height, ..top };
        let at = self.nodes.len();
        self.node(id, r, Role::Group, "", "");
        let (fill, line) = (self.theme.card, self.theme.card_stroke);
        if let Some(c) = &mut self.canvas { c.fill(r, 8.0, fill); }
        self.card_top = r.y + 1.0;
        let used = self.within(r.inset(1.0, 1.0), f) + 2.0;
        if let Some(c) = &mut self.canvas { c.stroke(r, 8.0, 1.0, line); }
        if let Some(n) = self.nodes.get_mut(at) {
            n.rect.h = used;
            n.shown = n.rect.intersect(self.clip);
        }
        // Its round corners can come into view or leave it while the part that shows is as large as before.
        self.note(Rect { h: used, ..top }, (top.y.to_bits(), used.to_bits()));
        self.space(used);
    }

    /// Line above a row of a card, except above the first one.
    pub fn divider(&mut self, row: Rect) {
        let color = self.theme.divider;
        if row.y > self.card_top { self.rule(row, color); }
    }

    /// A line along the top of `r`.
    pub fn rule(&mut self, r: Rect, color: Color) {
        if let Some(c) = &mut self.canvas { return c.rule(r, color); }
        self.note(Rect { y: r.y - 0.5, h: 2.0, ..r }, color); // where whole pixels are
    }

    /// The part of `f` that fits in `r`, with a scroll bar when there is more.
    pub fn scroll(&mut self, id: Id, r: Rect, f: &mut dyn FnMut(&mut Ui<'a>)) {
        let offset = self.offset(id);
        let mut content = 0.0;
        self.clipped(id, r, &mut |ui| content = ui.within(Rect { y: r.y - offset, h: f32::INFINITY, ..r }, f));
        self.scroll_bar(id, r, content, None);
    }

    pub(super) fn offset(&self, id: Id) -> f32 { self.state.areas.iter().find(|a| a.id == id).map_or(0.0, |a| a.offset) }

    /// So far outside of what shows that nothing need be made for it; Tab still finds the next control beyond the edge.
    pub fn is_far(&self, r: Rect) -> bool { self.clip.inset(0.0, -200.0).intersect(r).is_empty() }

    /// Nothing `f` makes shows or can be hit outside `r`.
    pub(super) fn clipped(&mut self, id: Id, r: Rect, f: &mut dyn FnMut(&mut Ui<'a>)) {
        let rows = self.canvas.as_mut().map(|c| c.clip(r));
        let old = (self.clip, self.scroll.replace(id));
        self.clip = old.0.intersect(r);
        f(self);
        (self.clip, self.scroll) = old;
        if let (Some(c), Some(rows)) = (&mut self.canvas, rows) { c.unclip(rows); }
    }

    /// Records how much there is to scroll and shows the thumb. `show`: rows of the content that must be visible.
    pub(super) fn scroll_bar(&mut self, id: Id, view: Rect, content: f32, show: Option<Range<f32>>) {
        let mut a = Area { id, view, content, offset: self.offset(id) };
        let before = a.offset;
        if let Some(s) = show { a.offset = reveal(a.offset, view.h, s.start, s.end); }
        a.offset = a.offset.clamp(0.0, (content - view.h).max(0.0));
        if let Some((y, h)) = thumb(&a) {
            const REACH: f32 = 12.0;
            let strip = Rect::new(view.right() - REACH, view.y, REACH, view.h);
            let bar = id.at(usize::MAX - 1);
            let r = self.node(bar, strip, Role::Thumb, "", "");
            self.tag((y as i32, h as i32));
            if let Some(p) = r.drag {
                // Where the thumb was taken stays under the pointer; a press beside it brings its middle there.
                let grab = *self.state.grab.get_or_insert(if (y..y + h).contains(&p.y) { p.y - y } else { h / 2.0 });
                a.offset = ((p.y - grab - view.y - TRACK_END) / (view.h - 2.0 * TRACK_END - h).max(1.0) * (content - view.h)).round().clamp(0.0, content - view.h);
            }
            if r.released { self.state.grab = None; }
            let (w, color) = (if r.hot { 6.0 } else { 3.0 }, if r.pressed { self.theme.text2 } else { self.theme.strong });
            if let Some(c) = &mut self.canvas { c.fill(Rect::new(view.right() - 3.0 - w, y, w, h), w / 2.0, color); }
        }
        if self.canvas.is_none() {
            self.used |= a.offset != before;
            self.areas.push(a);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(n: usize, role: Role) -> Node {
        let rect = Rect::new(0.0, n as f32 * 40.0, 100.0, 32.0);
        Node { id: id(n), rect, shown: rect, role, name: String::new(), value: String::new(), checked: None, enabled: true, group: None, area: None, hash: 0 }
    }
    fn id(n: usize) -> Id { Id::new("n").at(n) }
    fn on(n: usize) -> Pt { Pt { x: 5.0, y: n as f32 * 40.0 + 5.0 } }

    #[test]
    fn only_what_changed_is_repainted() {
        let old: Vec<_> = (0..6).map(|n| node(n, Role::Button)).collect();
        assert!(changed(&old, &old).is_empty());
        let mut new = old.clone();
        new[2].hash = 1;
        assert_eq!(changed(&old, &new), [old[2].rect]);
        let mut new = old.clone();
        let gone = new.remove(3);
        assert_eq!(changed(&old, &new), [gone.rect]);
        assert_eq!(changed(&new, &old), [gone.rect]);
        let mut new = old.clone();
        new[5].shown.y += 8.0;
        assert_eq!(changed(&old, &new), [old[5].shown, new[5].shown]);
        // Two nodes that changed places in the list but not on screen.
        let mut new = old.clone();
        new.swap(1, 4);
        assert!(changed(&old, &new).is_empty());
        // What is scrolled away needs no paint.
        let mut new = old.clone();
        new[0].shown = Rect::default();
        assert_eq!(changed(&old, &new), [old[0].rect]);
    }

    #[test]
    fn tab_visits_every_control_once() {
        let mut nodes: Vec<_> = [Role::Heading, Role::Button, Role::Switch, Role::Text, Role::Radio, Role::Radio, Role::Radio, Role::Slider].into_iter().enumerate().map(|(n, r)| node(n, r)).collect();
        for n in &mut nodes[4..7] { n.group = Some(id(99)); }
        nodes[5].checked = Some(true);
        nodes[2].enabled = false;
        let walk = |back| {
            let mut at = None;
            std::array::from_fn::<_, 5, _>(|_| { at = next_focus(&nodes, at, back); nodes.iter().position(|n| Some(n.id) == at).unwrap() })
        };
        assert_eq!(walk(false), [1, 5, 7, 1, 5]);
        assert_eq!(walk(true), [7, 5, 1, 7, 5]);
        // From a segment that is not the chosen one Tab still leaves the group.
        assert_eq!(next_focus(&nodes, Some(id(4)), false), Some(id(7)));
        assert_eq!(next_focus(&nodes, Some(id(6)), true), Some(id(1)));
        assert_eq!(next_focus(&nodes[..1], None, false), None);
        // The focused control went away.
        assert_eq!(next_focus(&nodes, Some(id(50)), false), Some(id(1)));
    }

    #[test]
    fn arrows_stay_in_the_group() {
        let mut nodes: Vec<_> = (0..5).map(|n| node(n, Role::Radio)).collect();
        for n in &mut nodes[1..4] { n.group = Some(id(99)); }
        nodes[2].enabled = false;
        assert_eq!(next_in_group(&nodes, id(1), false), Some(id(3)));
        assert_eq!(next_in_group(&nodes, id(3), false), None);
        assert_eq!(next_in_group(&nodes, id(3), true), Some(id(1)));
        assert_eq!(next_in_group(&nodes, id(0), false), None);
    }

    #[test]
    fn a_list_draws_only_rows_that_show() {
        assert_eq!(visible_rows(0.0, 160.0, 48.0, 10_000), 0..4);
        assert_eq!(visible_rows(48.0, 96.0, 48.0, 10_000), 1..3);
        assert_eq!(visible_rows(47.0, 96.0, 48.0, 10_000), 0..3);
        assert_eq!(visible_rows(479_900.0, 160.0, 48.0, 10_000), 9_997..10_000);
        assert_eq!(visible_rows(0.0, 160.0, 48.0, 2), 0..2);
        assert_eq!(visible_rows(0.0, 160.0, 48.0, 0), 0..0);
        assert_eq!(visible_rows(500.0, 160.0, 48.0, 2), 2..2);
    }

    #[test]
    fn scrolling_shows_the_whole_row_with_the_least_move() {
        assert_eq!(reveal(100.0, 200.0, 120.0, 168.0), 100.0);
        assert_eq!(reveal(100.0, 200.0, 48.0, 96.0), 48.0);
        assert_eq!(reveal(100.0, 200.0, 288.0, 336.0), 136.0);
        assert_eq!(reveal(0.0, 30.0, 48.0, 96.0), 48.0, "taller than the view: its top");
    }

    #[test]
    fn the_thumb_shows_how_much_there_is() {
        let area = |content, offset| Area { id: id(0), view: Rect::new(0.0, 10.0, 50.0, 200.0), content, offset };
        assert_eq!(thumb(&area(200.0, 0.0)), None);
        assert_eq!(thumb(&area(400.0, 0.0)), Some((14.0, 96.0)));
        assert_eq!(thumb(&area(400.0, 200.0)), Some((110.0, 96.0)));
        assert_eq!(thumb(&area(480_000.0, 479_800.0)), Some((174.0, 32.0)));
    }

    #[test]
    fn ids_of_parts_do_not_meet() {
        let all: std::collections::HashSet<_> = ["a", "b", "row"].iter().flat_map(|k| (0..1000).flat_map(|i| [Id::new(k).at(i), Id::new(k).at(i).at(0)])).collect();
        assert_eq!(all.len(), 6000);
    }

    /// A window with nodes 0 (button), 1 (switch) and 2 (slider).
    fn window() -> UiState { UiState { nodes: vec![node(0, Role::Button), node(1, Role::Switch), node(2, Role::Slider)], ..Default::default() } }

    #[test]
    fn a_click_needs_press_and_release_on_the_same_node() {
        let mut s = window();
        s.route(Event::Move(on(0)));
        assert_eq!((s.hot, s.pressed), (Some(id(0)), None));
        assert_eq!(s.route(Event::Down(on(0))).clicked, None);
        assert_eq!((s.pressed, s.focus, s.show_focus), (Some(id(0)), Some(id(0)), false));
        assert_eq!(s.route(Event::Up(on(0))).clicked, Some(id(0)));
        s.route(Event::Down(on(0)));
        s.route(Event::Move(on(1)));
        assert_eq!(s.hot, None, "while pressed nothing else lights up");
        let r = s.route(Event::Up(on(1)));
        assert_eq!((r.clicked, r.released), (None, Some(id(0))));
        assert_eq!(s.hot, Some(id(1)));
        s.route(Event::Leave);
        assert_eq!(s.hot, None);
    }

    #[test]
    fn a_drag_goes_on_outside_and_ends_with_one_release() {
        let mut s = window();
        assert_eq!(s.route(Event::Down(on(2))).drag, Some((id(2), on(2))));
        assert_eq!(s.route(Event::Move(on(9))).drag, Some((id(2), on(9))));
        s.route(Event::Leave);
        assert_eq!(s.route(Event::Up(on(9))).released, Some(id(2)));
        assert_eq!(s.route(Event::Move(on(2))).drag, None);
    }

    #[test]
    fn the_last_node_under_the_pointer_wins_even_when_disabled() {
        let mut s = window();
        s.nodes[1].rect = s.nodes[0].rect;
        s.nodes[1].shown = s.nodes[0].rect;
        s.route(Event::Move(on(0)));
        assert_eq!(s.hot, Some(id(1)));
        s.nodes[1].enabled = false;
        s.route(Event::Move(on(0)));
        assert_eq!(s.hot, None);
        s.nodes[1].role = Role::Text;
        s.route(Event::Move(on(0)));
        assert_eq!(s.hot, Some(id(0)));
    }

    #[test]
    fn keys_go_to_the_focus_and_the_rest_is_free() {
        let mut s = window();
        assert_eq!(s.route(Event::Key(Key::Enter)).free, Some(Key::Enter), "no focus: Enter is for the main button");
        s.route(Event::Key(Key::Tab));
        assert_eq!((s.focus, s.show_focus), (Some(id(0)), true));
        let r = s.route(Event::Key(Key::Enter));
        assert_eq!((r.clicked, r.free), (Some(id(0)), None));
        s.route(Event::Key(Key::Tab));
        assert_eq!(s.route(Event::Key(Key::Space)).clicked, Some(id(1)));
        assert_eq!(s.route(Event::Key(Key::Escape)).free, Some(Key::Escape));
        s.route(Event::Key(Key::Tab));
        assert_eq!(s.route(Event::Key(Key::Right)).key, Some((id(2), Key::Right)));
        assert_eq!(s.route(Event::Key(Key::Enter)).free, Some(Key::Enter), "a slider has no use for it");
        s.route(Event::Down(on(0)));
        assert!(!s.show_focus);
    }

    #[test]
    fn a_drag_that_is_taken_away_ends_without_a_click() {
        let mut s = window();
        s.route(Event::Down(on(0)));
        let r = s.route(Event::Cancel);
        assert_eq!((r.clicked, r.released, s.pressed), (None, Some(id(0)), None));
        assert_eq!(s.route(Event::Cancel), Routed::default(), "also comes after every normal release");
        assert_eq!(s.route(Event::Press(id(1))).clicked, Some(id(1)));
    }

    #[test]
    fn the_wheel_scrolls_the_inner_area_and_tab_brings_the_focus_into_view() {
        let mut s = window();
        let area = |n, view, content| Area { id: id(n), view, content, offset: 0.0 };
        s.areas = vec![area(10, Rect::new(0.0, 0.0, 200.0, 100.0), 500.0), area(11, Rect::new(100.0, 0.0, 100.0, 100.0), 150.0)];
        s.route(Event::Scroll(Pt { x: 150.0, y: 5.0 }, 80.0));
        s.route(Event::Scroll(Pt { x: 50.0, y: 5.0 }, 80.0));
        s.route(Event::Scroll(Pt { x: 50.0, y: 5.0 }, -30.0));
        assert_eq!((s.areas[0].offset, s.areas[1].offset), (50.0, 50.0));
        s.areas[0].offset = 0.0;
        s.nodes[2].area = Some(id(10));
        s.route(Event::Key(Key::BackTab));
        assert_eq!((s.focus, s.areas[0].offset), (Some(id(2)), 12.0));
    }
}
