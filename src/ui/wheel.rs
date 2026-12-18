//! Radial wheel (SPEC S01/S02). Geometry is a pure function (tested); the window is a transparent,
//! topmost egui viewport placed by the Windows adapter in physical pixels.
//!
//! The window is created once at start-up and kept hidden, so opening it is a move + show (no GL context
//! creation while the user is mid-drag).
use crate::{domain::{context::FileContext, registry::{self, Descriptor, Mode, Op}}, platform, ui::{i18n::{pick, tr}, icons, theme}};
use eframe::egui::{self, epaint::Mesh, pos2, vec2, Color32, ImageSource, Pos2, Rect, Stroke, Vec2};
use std::{f32::consts::TAU, path::PathBuf, sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant}};

pub const TITLE: &str = "Gdra wheel";
/// Window side in points (leaves room for the hovered segment to grow).
const SIZE: f32 = 400.0;
const HUB: f32 = 62.0;
const OUTER: f32 = 176.0;
/// Hover this long on a group to open it (SPEC §5.5 default 350 ms).
const DWELL: Duration = Duration::from_millis(350);
const OPEN_ANIM: f32 = 0.18;
const SWITCH_ANIM: f32 = 0.22;

/// SPEC FR-GEN-012: no bloom/rotation when set.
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
        }
    }
}

/// Root ring of `mode`: ungrouped operations, then one entry per submenu. Without a context everything is shown
/// (the drag has not reached the wheel yet); the choice is re-checked against the dropped files.
pub fn entries(mode: Mode, ctx: Option<&FileContext>) -> Vec<Entry> {
    let ops: Vec<Descriptor> = match ctx { Some(c) => registry::available(mode, c), None => registry::all().into_iter().filter(|d| d.mode == mode).collect() };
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
    /// +1 = new ring turns in clockwise (next mode / into a submenu), -1 = back.
    switch_dir: f32,
    focus: bool,
}

impl Default for Wheel {
    fn default() -> Self {
        let long_ago = Instant::now() - Duration::from_secs(10);
        Self { open: false, drag: false, anchor: (0, 0), mode: Mode::Convert, files: None, sub: None, hover: Hit::Outside, hover_since: Instant::now(),
            drag_ended: None, opened_at: long_ago, switched_at: long_ago, switch_dir: 1.0, focus: false }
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
        if self.open { self.mode = self.mode.next(); self.sub = None; self.switched(1.0); }
    }
    pub fn drag_ended(&mut self) { if self.open && self.drag { self.drag_ended = Some(Instant::now()); } }
    pub fn close(&mut self) { self.open = false; platform::WHEEL_OPEN.store(false, Ordering::Relaxed); }
    fn switched(&mut self, dir: f32) { self.switched_at = Instant::now(); self.switch_dir = dir; self.hover = Hit::Outside; }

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
        let dwelled = self.hover_since.elapsed() >= DWELL;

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
                    Some(Entry::Group(..)) => { self.sub = Some(i); self.switched(1.0); }
                    e => { picked = choose(e, self.files.clone()); if picked.is_some() { self.close(); } }
                },
                Hit::Center if self.sub.is_some() => { self.sub = None; self.switched(-1.0); }
                _ => self.close(),
            }
        } else if dwelled && self.drag {
            match h {
                Hit::Segment(i) if self.sub.is_none() && matches!(ring.get(i), Some(Entry::Group(..))) => { self.sub = Some(i); self.switched(1.0); }
                Hit::Center if self.sub.is_some() => { self.sub = None; self.switched(-1.0); }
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
        let scale = 0.82 + 0.18 * open;
        let (r0, r1) = (HUB * scale + 3.0, OUTER * scale);
        // A new ring (mode change, submenu) turns in from a few degrees back and fades in.
        let turn = (1.0 - switch) * 0.35 * self.switch_dir;
        let fade = |col: Color32, t: f32| col.gamma_multiply(t.clamp(0.0, 1.0));
        let p = ui.painter().clone();

        p.circle_filled(c, r1 + 6.0, fade(Color32::from_black_alpha(60), open));
        p.circle_filled(c, r1, fade(theme::surface(), open));
        let n = ring.len().max(1);
        let step = TAU / n as f32;
        for (i, e) in ring.iter().enumerate() {
            let glow = ui.ctx().animate_bool_with_time(egui::Id::new(("wheel-hover", self.mode as u8, self.sub, i)), h == Hit::Segment(i), 0.12);
            let a = mid_angle(i, n) - turn;
            let grow = 8.0 * glow;
            let alpha = open * switch;
            p.add(sector(c, r0, r1 + grow, a - step / 2.0, a + step / 2.0, fade(lerp(theme::surface_alt(), theme::accent(), glow), alpha)));
            let ink = fade(lerp(theme::fg(), theme::on_accent(), glow), alpha);
            let at = polar(c, a, (r0 + r1 + grow) / 2.0);
            egui::Image::new(e.icon()).tint(ink).paint_at(ui, Rect::from_center_size(at - vec2(0.0, 11.0), Vec2::splat(20.0)));
            let chord = 2.0 * ((r0 + r1) / 2.0) * (step / 2.0).sin();
            let galley = p.layout(e.label().to_string(), theme::bold_font(12.5), ink, (chord * 0.86).min(r1 - r0 - 8.0));
            p.galley(at + vec2(-galley.size().x / 2.0, 3.0), galley, ink);
            if matches!(e, Entry::Group(..)) {
                // Dots on the rim mark a submenu (opens after a short hover, or on click).
                for k in [-1.0f32, 0.0, 1.0] { p.circle_filled(polar(c, a + k * 0.045, r1 + grow - 8.0), 2.0, ink); }
            }
        }
        // Thin dividers: the ring stays fully covered but reads as separate buttons.
        if n > 1 {
            for i in 0..n {
                let a = mid_angle(i, n) - turn - step / 2.0;
                p.line_segment([polar(c, a, r0), polar(c, a, r1)], Stroke::new(2.0, fade(theme::surface(), open)));
            }
        }
        p.circle_stroke(c, r1, Stroke::new(1.0, fade(theme::border(), open)));

        // Hub: mode or submenu title, item count, and a strip showing which of the three modes is on.
        let hub_hot = ui.ctx().animate_bool_with_time(egui::Id::new("wheel-hub"), h == Hit::Center, 0.12);
        p.circle_filled(c, HUB * scale, fade(lerp(theme::bg(), theme::surface_alt(), hub_hot), open));
        p.circle_stroke(c, HUB * scale, Stroke::new(1.5, fade(theme::accent(), open)));
        let top = title.unwrap_or(pick(self.mode.label().0, self.mode.label().1));
        p.text(c - vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, top, theme::bold_font(14.5), fade(theme::fg(), open * switch));
        let sub = match (self.files.as_ref().map(|f| f.items.len()), self.sub.is_some()) {
            (_, true) => tr("centre: back", "giữa: quay lại").to_string(),
            (Some(n), _) => format!("{n} {}", tr("item(s)", "mục")),
            (None, _) if !self.drag => tr("Copy files first", "Hãy Ctrl+C file").to_string(),
            _ => tr("Shift: next", "Shift: đổi").to_string(),
        };
        p.text(c + vec2(0.0, 3.0), egui::Align2::CENTER_CENTER, sub, egui::FontId::proportional(11.0), fade(theme::fg_muted(), open));
        let x = ui.ctx().animate_value_with_time(egui::Id::new("wheel-mode-dot"), self.mode as u8 as f32, if reduced { 0.0 } else { SWITCH_ANIM });
        for k in 0..3 { p.circle_filled(c + vec2((k as f32 - 1.0) * 12.0, 24.0), 2.5, fade(theme::border(), open)); }
        p.rect_filled(Rect::from_center_size(c + vec2((x - 1.0) * 12.0, 24.0), vec2(12.0, 5.0)), 3.0, fade(theme::accent(), open));
        if ring.is_empty() {
            p.text(c + vec2(0.0, (r0 + r1) / 2.0), egui::Align2::CENTER_CENTER, tr("Nothing fits these files", "Không có thao tác phù hợp"),
                egui::FontId::proportional(12.0), fade(theme::fg_muted(), open));
        }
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
    fn sector_mesh_indices_are_valid() {
        let m = sector(pos2(0.0, 0.0), 10.0, 20.0, 0.0, 1.0, Color32::WHITE);
        assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()));
    }
}
