//! Radial wheel (SPEC S01/S02). Geometry is a pure function (tested); the window is a transparent,
//! topmost egui viewport placed by the Windows adapter in physical pixels.
//!
//! The window is created once at start-up and kept hidden, so opening it is a move + show (no GL context
//! creation while the user is mid-drag).
use crate::{domain::{context::FileContext, registry::{self, Descriptor, Mode, Op}}, platform, ui::{i18n::{pick, tr}, icons, theme}};
use eframe::egui::{self, epaint::Mesh, pos2, vec2, Color32, ImageSource, Pos2, Rect, Stroke, Vec2};
use std::{f32::consts::TAU, path::PathBuf, sync::atomic::{AtomicBool, AtomicU32, Ordering}, time::{Duration, Instant}};

pub const TITLE: &str = "Gdra wheel";
/// Window side in points (leaves room for the hovered segment to grow).
const SIZE: f32 = 400.0;
const HUB: f32 = 62.0;
const OUTER: f32 = 176.0;
/// Hover this long on a group (or the centre, to go back) before the wheel acts. Set in Settings; 1 s by default
/// so passing over a group on the way to another item does not open it.
pub static DWELL_MS: AtomicU32 = AtomicU32::new(1000);
/// Operation ids the user removed from the wheel (Settings › Wheel, SPEC S14).
pub static HIDDEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
/// Operation ids in the order the user dragged them to (Settings › Wheel); ids not listed keep the built-in order after.
pub static ORDER: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// `ops` in the user's order. Stable, so operations the user never moved keep their registry order.
pub fn ordered(mut ops: Vec<Descriptor>) -> Vec<Descriptor> {
    let order = ORDER.lock().map(|o| o.clone()).unwrap_or_default();
    ops.sort_by_key(|d| order.iter().position(|o| o == d.id).unwrap_or(usize::MAX));
    ops
}
const OPEN_ANIM: f32 = 0.18;
const SWITCH_ANIM: f32 = 0.24;

/// SPEC FR-GEN-012: no grow/fade when set (Settings › Reduce motion).
pub static REDUCED_MOTION: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit { Center, Segment(usize), Outside }

/// Which part of a wheel with `n` segments (first one centered at the top, clockwise) is at `v` from the center.
pub fn hit(v: Vec2, n: usize, hub: f32, outer: f32) -> Hit {
    let r = v.length();
    if r < hub { return Hit::Center; }
    if r > outer + 12.0 || n == 0 { return Hit::Outside; }
    let step = TAU / n as f32;
    let a = (v.x.atan2(-v.y) + step / 2.0).rem_euclid(TAU); // 0 = straight up
    Hit::Segment(((a / step) as usize).min(n - 1))
}

/// Angle (radians, 0 = up, clockwise) of the middle of segment `i`.
fn mid_angle(i: usize, n: usize) -> f32 { i as f32 * TAU / n as f32 }
fn polar(c: Pos2, a: f32, r: f32) -> Pos2 { c + vec2(a.sin(), -a.cos()) * r }

/// Filled ring sector from angle `a0` to `a1` between radii `r0` and `r1`.
fn sector(c: Pos2, r0: f32, r1: f32, a0: f32, a1: f32, color: Color32) -> Mesh {
    let mut m = Mesh::default();
    let steps = ((a1 - a0).abs() * 40.0).ceil().max(4.0) as u32;
    for k in 0..=steps {
        let a = a0 + (a1 - a0) * k as f32 / steps as f32;
        m.colored_vertex(polar(c, a, r0), color);
        m.colored_vertex(polar(c, a, r1), color);
        if k > 0 { let i = 2 * k; m.add_triangle(i - 2, i - 1, i); m.add_triangle(i - 1, i + 1, i); }
    }
    m
}

fn ease_out(t: f32) -> f32 { 1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3) }

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()), m(a.a(), b.a()))
}

#[derive(Clone)]
pub enum Entry { Leaf(Descriptor), Group((&'static str, &'static str), Vec<Descriptor>) }

impl Entry {
    fn label(&self) -> &str { match self { Self::Leaf(d) => pick(d.label.0, d.label.1), Self::Group(g, _) => pick(g.0, g.1) } }
    fn icon(&self) -> ImageSource<'static> {
        let op = match self { Self::Leaf(d) => d.op, Self::Group(_, v) => v[0].op };
        match (self, op) {
            (Self::Group(..), Op::Convert(_)) => icons::sliders(),
            (_, Op::Convert(_)) => icons::image(),
            (_, Op::Rotate(_)) => icons::convert(),
            (_, Op::Flip(_)) => icons::layers(),
            (_, Op::Grayscale) => icons::eye(),
            (_, Op::Compress(_)) => icons::compress(),
            (_, Op::Reveal) => icons::folder(),
            (_, Op::CopyPath) => icons::link(),
            (_, Op::CopyName) => icons::info(),
            (_, Op::Terminal) => icons::monitor(),
            (_, Op::CopyTo) => icons::download(),
            (_, Op::MoveTo) => icons::upload(),
            (_, Op::Zip) => icons::zap(),
            (_, Op::StripMetadata) => icons::trash(),
            (_, Op::Extract) => icons::archive(),
            (_, Op::Info) => icons::info(),
            (_, Op::Edit(_)) => icons::edit(),
            (_, Op::Audio(_)) => icons::convert(),
        }
    }
}

/// Root ring of `mode`: ungrouped operations, then one entry per submenu. Without a context everything is shown
/// (the drag has not reached the wheel yet); the choice is re-checked against the dropped files.
pub fn entries(mode: Mode, ctx: Option<&FileContext>) -> Vec<Entry> {
    let ops: Vec<Descriptor> = match ctx { Some(c) => registry::available(mode, c), None => registry::all().into_iter().filter(|d| d.mode == mode).collect() };
    let hidden = HIDDEN.lock().map(|h| h.clone()).unwrap_or_default();
    let ops = ordered(ops.into_iter().filter(|d| !hidden.iter().any(|h| h == d.id)).collect());
    let mut out: Vec<Entry> = Vec::new();
    for d in ops {
        match d.group {
            None => out.push(Entry::Leaf(d)),
            Some(g) => match out.iter_mut().find(|e| matches!(e, Entry::Group(x, _) if *x == g)) {
                Some(Entry::Group(_, v)) => v.push(d),
                _ => out.push(Entry::Group(g, vec![d])),
            },
        }
    }
    // A group with one member is just that member.
    out.into_iter().map(|e| match e { Entry::Group(_, mut v) if v.len() == 1 => Entry::Leaf(v.remove(0)), e => e }).collect()
}

/// How a new ring comes in: Shift (next mode) turns it in from 15° clockwise and lets it settle back; entering or leaving a submenu makes the
/// items rise out of the hub and fade in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Switch { Turn, FadeUp }

pub struct Wheel {
    pub open: bool,
    drag: bool,
    anchor: (i32, i32),
    pub mode: Mode,
    files: Option<FileContext>,
    sub: Option<usize>,
    hover: Hit,
    hover_since: Instant,
    drag_ended: Option<Instant>,
    opened_at: Instant,
    /// Last mode change or submenu enter/leave, for the ring transition.
    switched_at: Instant,
    switch: Switch,
    focus: bool,
    /// The open animation starts on the first painted frame, not when the signal arrived.
    painted: bool,
}

impl Default for Wheel {
    fn default() -> Self {
        let long_ago = Instant::now() - Duration::from_secs(10);
        Self { open: false, drag: false, anchor: (0, 0), mode: Mode::Convert, files: None, sub: None, hover: Hit::Outside, hover_since: Instant::now(),
            drag_ended: None, opened_at: long_ago, switched_at: long_ago, switch: Switch::Turn, focus: false, painted: false }
    }
}

/// What the user picked; the app runs it.
pub struct Pick { pub op: Descriptor, pub files: FileContext }

impl Wheel {
    pub fn open(&mut self, x: i32, y: i32, drag: bool, files: Vec<PathBuf>) {
        let mode = if drag { Mode::Convert } else { self.mode };
        *self = Self { open: true, drag, anchor: (x, y), mode, opened_at: Instant::now(), focus: !drag, ..Default::default() };
        if !files.is_empty() { self.files = Some(FileContext::new(files)); }
        platform::WHEEL_OPEN.store(true, Ordering::Relaxed);
    }
    pub fn cycle(&mut self) {
        if self.open { self.mode = self.mode.next(); self.sub = None; self.switched(Switch::Turn); }
    }
    pub fn drag_ended(&mut self) { if self.open && self.drag { self.drag_ended = Some(Instant::now()); } }
    pub fn close(&mut self) { self.open = false; platform::WHEEL_OPEN.store(false, Ordering::Relaxed); }
    fn switched(&mut self, how: Switch) { self.switched_at = Instant::now(); self.switch = how; self.hover = Hit::Outside; }

    fn ring(&self) -> (Vec<Entry>, Option<&'static str>) {
        let root = entries(self.mode, self.files.as_ref());
        match self.sub.and_then(|i| root.get(i).cloned()) {
            Some(Entry::Group(g, v)) => (v.into_iter().map(Entry::Leaf).collect(), Some(pick(g.0, g.1))),
            _ => (root, None),
        }
    }

    /// Call every frame (also while closed: keeps the window warm). Returns an operation when one is chosen.
    pub fn show(&mut self, root: &egui::Context) -> Option<Pick> {
        let mut picked = None;
        // Nothing in the builder changes between frames except visibility, so egui never recreates the window.
        let builder = egui::ViewportBuilder::default().with_title(TITLE).with_inner_size([SIZE, SIZE]).with_resizable(false)
            .with_decorations(false).with_transparent(true).with_always_on_top().with_taskbar(false)
            .with_active(false).with_drag_and_drop(true).with_position([-4000.0, -4000.0]).with_visible(self.open);
        root.show_viewport_immediate(egui::ViewportId::from_hash_of("gdra-wheel"), builder, |ui, _| {
            if self.open { picked = self.frame(ui); }
        });
        if self.open { root.request_repaint_after(Duration::from_millis(16)); }
        picked
    }

    fn frame(&mut self, ui: &mut egui::Ui) -> Option<Pick> {
        let ctx = &ui.ctx().clone();
        if !std::mem::replace(&mut self.painted, true) { self.opened_at = Instant::now(); }
        let ppp = platform::place(TITLE, self.anchor.0, self.anchor.1, SIZE).unwrap_or(ctx.pixels_per_point());
        if std::mem::take(&mut self.focus) { ctx.send_viewport_cmd(egui::ViewportCommand::Focus); } // click mode: keys go to the wheel
        let center = pos2(SIZE / 2.0, SIZE / 2.0);
        let cursor = platform::cursor_in(TITLE).map(|(x, y)| pos2(x / ppp, y / ppp)).or_else(|| ctx.pointer_hover_pos()).unwrap_or(center);
        let (hovered, dropped, clicked, escape, close) = ctx.input(|i| (
            i.raw.hovered_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>(),
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>(),
            i.pointer.primary_clicked(), i.key_pressed(egui::Key::Escape), i.viewport().close_requested()));
        if self.drag && self.files.is_none() && !hovered.is_empty() { self.files = Some(FileContext::new(hovered)); }

        let (ring, _) = self.ring();
        let h = hit(cursor - center, ring.len(), HUB, OUTER);
        if h != self.hover { self.hover = h; self.hover_since = Instant::now(); }
        let dwelled = self.hover_since.elapsed() >= Duration::from_millis(DWELL_MS.load(Ordering::Relaxed) as u64);

        let mut picked = None;
        let choose = |e: Option<&Entry>, files: Option<FileContext>| -> Option<Pick> {
            let (Some(Entry::Leaf(d)), Some(files)) = (e, files) else { return None };
            Some(Pick { op: *d, files })
        };
        if escape || close { self.close(); }
        else if !dropped.is_empty() {
            // Release in drag mode: a leaf runs; centre, outside or a group cancels (SPEC §5.5).
            if let Hit::Segment(i) = h { picked = choose(ring.get(i), Some(FileContext::new(dropped))); }
            self.close();
        } else if clicked && !self.drag {
            match h {
                Hit::Segment(i) => match ring.get(i) {
                    Some(Entry::Group(..)) => { self.sub = Some(i); self.switched(Switch::FadeUp); }
                    e => { picked = choose(e, self.files.clone()); if picked.is_some() { self.close(); } }
                },
                Hit::Center if self.sub.is_some() => { self.sub = None; self.switched(Switch::FadeUp); }
                _ => self.close(),
            }
        } else if dwelled && self.drag {
            match h {
                Hit::Segment(i) if self.sub.is_none() && matches!(ring.get(i), Some(Entry::Group(..))) => { self.sub = Some(i); self.switched(Switch::FadeUp); }
                Hit::Center if self.sub.is_some() => { self.sub = None; self.switched(Switch::FadeUp); }
                _ => {}
            }
        }
        // The drag ended somewhere else: no drop arrives, so give up.
        if self.drag_ended.is_some_and(|t| t.elapsed() > Duration::from_millis(500)) { self.close(); }

        if self.open {
            let (ring, title) = self.ring(); // may have changed (submenu / mode)
            let h = hit(cursor - center, ring.len(), HUB, OUTER);
            self.paint(ui, center, &ring, title, h);
        }
        picked
    }

    fn paint(&self, ui: &mut egui::Ui, c: Pos2, ring: &[Entry], title: Option<&str>, h: Hit) {
        let reduced = REDUCED_MOTION.load(Ordering::Relaxed);
        let progress = |since: Instant, secs: f32| if reduced { 1.0 } else { ease_out(since.elapsed().as_secs_f32() / secs) };
        let open = progress(self.opened_at, OPEN_ANIM);
        let switch = progress(self.switched_at, SWITCH_ANIM);
        let fade = |col: Color32, t: f32| col.gamma_multiply(t.clamp(0.0, 1.0));
        let p = ui.painter().clone();

        // Whole wheel: grows from 82 % when it opens.
        let scale = 0.82 + 0.18 * open;
        let hub = HUB * scale;
        let r0 = hub + 3.0;
        let full = OUTER * scale;
        // Items: a submenu rises out of the hub (outer edge sweeps from hub to rim); Shift keeps full size and turns.
        let (r1, items_alpha) = match self.switch {
            Switch::Turn => (full, open * switch),
            Switch::FadeUp => (r0 + (full - r0) * switch, open * switch),
        };
        let shift = match self.switch { Switch::FadeUp => (1.0 - switch) * 10.0, Switch::Turn => 0.0 }; // labels drift up into place
        // Shift: the ring arrives turned 15° and swings back to its place (submenus do not turn).
        let turn = match self.switch { Switch::Turn => (1.0 - switch) * 15f32.to_radians(), Switch::FadeUp => 0.0 };

        let season = crate::ui::season::current();
        let t = ui.input(|i| i.time) as f32;
        if let Some(s) = season {
            crate::ui::season::paint_back(&p, c, full, s, open, t);
            if !reduced { ui.ctx().request_repaint(); } // particles move while the wheel is open
        }
        let base = season.map_or(theme::surface_alt(), |s| { let (col, k) = s.tint(); lerp(theme::surface_alt(), col, k) });
        p.circle_filled(c, full + 6.0, fade(Color32::from_black_alpha(60), open));
        p.circle_filled(c, full, fade(theme::surface(), open));
        let n = ring.len().max(1);
        let step = TAU / n as f32;
        for (i, e) in ring.iter().enumerate() {
            let glow = ui.ctx().animate_bool_with_time(egui::Id::unique(("wheel-hover", self.mode as u8, self.sub, i)), h == Hit::Segment(i), 0.12);
            let a = mid_angle(i, n) + turn;
            let grow = 6.0 * glow;
            p.add(sector(c, r0, r1 + grow, a - step / 2.0, a + step / 2.0, fade(lerp(base, theme::accent(), glow), items_alpha)));
            let ink = fade(lerp(theme::fg(), theme::on_accent(), glow), items_alpha);
            // Icon + label centred as one block on the middle of the band.
            let at = polar(c, a, (r0 + r1) / 2.0) + vec2(0.0, shift);
            let chord = 2.0 * ((r0 + r1) / 2.0) * (step / 2.0).sin();
            let galley = p.layout(e.label().to_string(), theme::bold_font(12.5), ink, (chord * 0.86).min(r1 - r0 - 10.0).max(40.0));
            let block = 20.0 + 4.0 + galley.size().y;
            let top = at.y - block / 2.0;
            egui::Image::new(e.icon()).tint(ink).paint_at(ui, Rect::from_center_size(pos2(at.x, top + 10.0), Vec2::splat(20.0)));
            p.galley(pos2(at.x - galley.size().x / 2.0, top + 24.0), galley, ink);
            if matches!(e, Entry::Group(..)) {
                // Three dots on the rim mark a submenu.
                for k in [-1.0f32, 0.0, 1.0] { p.circle_filled(polar(c, a + k * 0.04, r1 + grow - 7.0), 1.8, ink); }
            }
        }
        // Dividers on the exact segment edges, from the hub to the rim.
        if n > 1 {
            for i in 0..n {
                let a = mid_angle(i, n) + turn - step / 2.0;
                p.line_segment([polar(c, a, r0), polar(c, a, full)], Stroke::new(2.0, fade(theme::surface(), open)));
            }
        }

        if let Some(s) = season {
            crate::ui::season::paint_front(&p, c, full, s, open, self.opened_at.elapsed().as_secs_f32(), t, !reduced, SIZE);
        }

        // Hub: mode or submenu title, item count, slider dots.
        let hub_hot = ui.ctx().animate_bool_with_time(egui::Id::unique("wheel-hub"), h == Hit::Center, 0.12);
        p.circle_filled(c, hub, fade(lerp(theme::bg(), theme::surface_alt(), hub_hot), open));
        p.circle_stroke(c, hub, Stroke::new(1.5, fade(theme::accent(), open)));
        let top = title.unwrap_or(pick(self.mode.label().0, self.mode.label().1));
        p.text(c - vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, top, theme::bold_font(14.5), fade(theme::fg(), open * switch));
        let sub = match (self.files.as_ref().map(|f| f.items.len()), self.sub.is_some()) {
            (_, true) => tr("centre: back", "giữa: quay lại").to_string(),
            (Some(n), _) => format!("{n} {}", if n == 1 { tr("item", "mục") } else { tr("items", "mục") }),
            (None, _) if !self.drag => tr("Copy files first", "Hãy Ctrl+C file").to_string(),
            _ => tr("Shift: next", "Shift: đổi").to_string(),
        };
        p.text(c + vec2(0.0, 3.0), egui::Align2::CENTER_CENTER, sub, egui::FontId::proportional(11.0), fade(theme::fg_muted(), open));
        slider_dots(ui, c + vec2(0.0, 24.0), 3, self.mode as usize, reduced, open);
        if ring.is_empty() {
            p.text(c + vec2(0.0, (r0 + full) / 2.0), egui::Align2::CENTER_CENTER, tr("Nothing fits these files", "Không có thao tác phù hợp"),
                egui::FontId::proportional(12.0), fade(theme::fg_muted(), open));
        }
    }
}

/// Hero-slider style page dots: the current one stretches into a pill and the others make room.
fn slider_dots(ui: &egui::Ui, center: Pos2, count: usize, current: usize, reduced: bool, alpha: f32) {
    let (dot, pill, gap) = (6.0, 18.0, 5.0);
    let widths: Vec<f32> = (0..count).map(|k| {
        let t = ui.ctx().animate_bool_with_time(egui::Id::unique(("wheel-dot", k)), k == current, if reduced { 0.0 } else { SWITCH_ANIM });
        dot + (pill - dot) * t
    }).collect();
    let total = widths.iter().sum::<f32>() + gap * (count.saturating_sub(1)) as f32;
    let mut x = center.x - total / 2.0;
    for w in &widths {
        let t = (w - dot) / (pill - dot);
        let col = lerp(theme::border(), theme::accent(), t).gamma_multiply(alpha);
        ui.painter().rect_filled(Rect::from_min_size(pos2(x, center.y - dot / 2.0), vec2(*w, dot)), dot / 2.0, col);
        x += w + gap;
    }
}

/// Wheel settings kept between runs: hotkey (Win32 MOD_* flags + virtual key) and the hover delay.
/// Default shortcuts, in `platform::HOTKEYS` order: Ctrl+Alt+Space, Ctrl+Alt+V, off, off.
pub const DEFAULT_KEYS: [(u32, u32); platform::SHORTCUTS] = [(0x3, 0x20), (0x3, 0x56), (0, 0), (0, 0)];

/// Shortcut and wheel settings kept between runs.
pub struct Prefs {
    pub keys: [(u32, u32); platform::SHORTCUTS],
    pub trigger: u32,
    pub dwell_ms: u32,
    /// Seasonal look: 0 off, 1–4 spring…winter, 5 by month.
    pub season: u8,
    /// Shortcut whose edit dialog is open, with the combination pressed so far.
    pub editing: Option<(usize, Option<(u32, u32)>)>,
}

impl Prefs {
    pub fn load(get: impl Fn(&str) -> String) -> Self {
        let pair = |s: &str| s.split_once(':').and_then(|(m, k)| Some((m.parse().ok()?, k.parse().ok()?)));
        let mut keys = DEFAULT_KEYS;
        let saved = get("hotkeys");
        if saved.is_empty() { if let Some(k) = pair(&get("hotkey")) { keys[0] = k; } } // setting from before there were several
        for (slot, s) in keys.iter_mut().zip(saved.split(';')) { if let Some(k) = pair(s) { *slot = k; } }
        let trigger = get("trigger").parse().ok().filter(|t| (1..=0xFE).contains(t) && *t != 0x1B).unwrap_or(0x10);
        if let Ok(mut h) = HIDDEN.lock() { *h = get("wheel_hidden").split(',').filter(|s| !s.is_empty()).map(String::from).collect(); }
        if let Ok(mut o) = ORDER.lock() { *o = get("wheel_order").split(',').filter(|s| !s.is_empty()).map(String::from).collect(); }
        let season = get("wheel_season").parse().ok().filter(|s| *s <= 5).unwrap_or(5);
        let p = Self { keys, trigger, dwell_ms: get("dwell_ms").parse().unwrap_or(1000).clamp(200, 2000), season, editing: None };
        p.apply();
        p
    }
    pub fn save(&self, s: &mut dyn eframe::Storage) {
        s.set_string("hotkeys", self.keys.iter().map(|(m, k)| format!("{m}:{k}")).collect::<Vec<_>>().join(";"));
        s.set_string("trigger", self.trigger.to_string());
        s.set_string("dwell_ms", self.dwell_ms.to_string());
        s.set_string("wheel_season", self.season.to_string());
        s.set_string("wheel_hidden", HIDDEN.lock().map(|h| h.join(",")).unwrap_or_default());
        s.set_string("wheel_order", ORDER.lock().map(|o| o.join(",")).unwrap_or_default());
    }
    pub fn apply(&self) {
        platform::set_hotkeys(&self.keys);
        platform::TRIGGER_VK.store(self.trigger, Ordering::Relaxed);
        DWELL_MS.store(self.dwell_ms, Ordering::Relaxed);
        crate::ui::season::CHOICE.store(self.season, Ordering::Relaxed);
    }
}

/// Why `combo` cannot be shortcut number `slot`: it needs Ctrl, Alt or Win (so typing is never taken), and two Gdra
/// shortcuts cannot share a combination.
pub fn shortcut_problem(keys: &[(u32, u32)], slot: usize, combo: (u32, u32)) -> Option<(&'static str, &'static str)> {
    if combo.0 & 0xB == 0 { return Some(("Use Ctrl, Alt or Win in the shortcut", "Phím tắt cần có Ctrl, Alt hoặc Win")); }
    if keys.iter().enumerate().any(|(i, k)| i != slot && *k == combo) { return Some(("Already used by another Gdra shortcut", "Đã dùng cho phím tắt khác của Gdra")); }
    None
}

/// Win32 virtual-key code for the keys a wheel shortcut may use (letters, digits, F1–F12, Space).
pub fn vk_of(key: egui::Key) -> Option<u32> {
    use egui::Key::*;
    let name = key.name();
    match key {
        Space => Some(0x20),
        F1 | F2 | F3 | F4 | F5 | F6 | F7 | F8 | F9 | F10 | F11 | F12 => name[1..].parse::<u32>().ok().map(|n| 0x6F + n),
        _ if name.len() == 1 && name.as_bytes()[0].is_ascii_alphanumeric() => Some(name.as_bytes()[0].to_ascii_uppercase() as u32),
        _ => None,
    }
}

/// "Ctrl+Alt+Space" for MOD_* flags and a virtual key.
pub fn hotkey_label(combo: (u32, u32)) -> String { hotkey_parts(combo).join("+") }

/// Key cap texts in reading order: modifiers, then the key.
pub fn hotkey_parts((mods, vk): (u32, u32)) -> Vec<String> {
    let mut v: Vec<String> = [(0x8, "Win"), (0x2, "Ctrl"), (0x1, "Alt"), (0x4, "Shift")].iter().filter(|(b, _)| mods & b != 0).map(|(_, n)| n.to_string()).collect();
    v.push(vk_name(vk));
    v
}

/// Short English key name for a Win32 virtual-key code, as printed on keyboards.
pub fn vk_name(vk: u32) -> String {
    let fixed = match vk {
        0x08 => "Backspace", 0x09 => "Tab", 0x0D => "Enter", 0x10 => "Shift", 0x11 => "Ctrl", 0x12 => "Alt", 0x13 => "Pause",
        0x14 => "Caps Lock", 0x1B => "Esc", 0x20 => "Space", 0x21 => "Page Up", 0x22 => "Page Down", 0x23 => "End", 0x24 => "Home",
        0x25 => "Left", 0x26 => "Up", 0x27 => "Right", 0x28 => "Down", 0x2C => "Print Screen", 0x2D => "Insert", 0x2E => "Delete",
        0x5B | 0x5C => "Win", 0x5D => "Menu", 0x6A => "Num *", 0x6B => "Num Plus", 0x6D => "Num -", 0x6E => "Num .", 0x6F => "Num /",
        0x90 => "Num Lock", 0x91 => "Scroll Lock", 0xBA => ";", 0xBB => "=", 0xBC => ",", 0xBD => "-", 0xBE => ".", 0xBF => "/",
        0xC0 => "`", 0xDB => "[", 0xDC => "\\", 0xDD => "]", 0xDE => "'", _ => "",
    };
    match vk {
        _ if !fixed.is_empty() => fixed.to_string(),
        0x30..=0x39 | 0x41..=0x5A => char::from_u32(vk).map(String::from).unwrap_or_default(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => format!("Key {vk:#04X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_testing() {
        assert_eq!(hit(vec2(0.0, 0.0), 6, 50.0, 170.0), Hit::Center);
        assert_eq!(hit(vec2(0.0, -100.0), 6, 50.0, 170.0), Hit::Segment(0)); // straight up = first
        assert_eq!(hit(vec2(100.0, 0.0), 4, 50.0, 170.0), Hit::Segment(1)); // right, clockwise
        assert_eq!(hit(vec2(-100.0, 0.0), 4, 50.0, 170.0), Hit::Segment(3));
        assert_eq!(hit(vec2(0.0, 300.0), 4, 50.0, 170.0), Hit::Outside);
        for k in 0..360 {
            let a = (k as f32).to_radians();
            assert!(matches!(hit(vec2(a.sin(), -a.cos()) * 120.0, 7, 50.0, 170.0), Hit::Segment(i) if i < 7));
        }
    }

    #[test]
    fn groups_fold_into_submenus() {
        let tools = entries(Mode::Tools, None);
        assert!(tools.iter().any(|e| matches!(e, Entry::Group(g, v) if g.0 == "Rotate" && v.len() == 3)));
        assert!(tools.len() <= 8, "root ring stays readable");
    }

    #[test]
    fn shortcut_rules() {
        let keys = DEFAULT_KEYS;
        assert!(shortcut_problem(&keys, 2, (0x4, 0x41)).is_some(), "Shift+A would eat typing");
        assert!(shortcut_problem(&keys, 2, (0x3, 0x20)).is_some(), "same as the wheel shortcut");
        assert!(shortcut_problem(&keys, 0, (0x3, 0x20)).is_none(), "keeping its own combination is fine");
        assert!(shortcut_problem(&keys, 2, (0x2, 0x50)).is_none());
        assert!(shortcut_problem(&keys, 2, (0x8, 0x45)).is_none(), "Win+E style is allowed");
    }

    #[test]
    fn hotkey_keys_and_labels() {
        assert_eq!(vk_of(egui::Key::Space), Some(0x20));
        assert_eq!(vk_of(egui::Key::G), Some(0x47));
        assert_eq!(vk_of(egui::Key::Num5), Some(0x35));
        assert_eq!(vk_of(egui::Key::F12), Some(0x7B));
        assert_eq!(vk_of(egui::Key::Escape), None);
        assert_eq!(hotkey_label((0x3, 0x20)), "Ctrl+Alt+Space");
        assert_eq!(hotkey_label((0x6, 0x7B)), "Ctrl+Shift+F12");
        assert_eq!(hotkey_label((0xA, 0x5A)), "Win+Ctrl+Z");
        assert_eq!(hotkey_parts((0x2, 0x6B)), ["Ctrl", "Num Plus"]);
        assert_eq!(vk_name(0x10), "Shift");
        assert_eq!(vk_name(0xDC), "\\");
    }

    #[test]
    fn sector_mesh_indices_are_valid() {
        let m = sector(pos2(0.0, 0.0), 10.0, 20.0, 0.0, 1.0, Color32::WHITE);
        assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()));
    }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    #[test]
    fn user_order_first_then_registry_order() {
        let ops: Vec<Descriptor> = registry::all().into_iter().filter(|d| d.mode == Mode::Convert).collect();
        let (a, b) = (ops[0].id, ops[2].id);
        *ORDER.lock().unwrap() = vec![b.to_string(), "gone.op".into(), a.to_string()];
        let out = ordered(ops.clone());
        *ORDER.lock().unwrap() = Vec::new();
        assert_eq!((out[0].id, out[1].id), (b, a));
        assert_eq!(out.len(), ops.len(), "nothing dropped");
        assert_eq!(out[2].id, ops[1].id, "the rest keep their order");
    }
}
