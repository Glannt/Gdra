//! Radial wheel (SPEC S01/S02). Geometry is a pure function (tested); the window is a transparent,
//! topmost egui viewport placed by the Windows adapter in physical pixels.
use crate::{domain::{context::FileContext, registry::{self, Descriptor, Mode}}, platform, ui::{i18n::{pick, tr}, theme}};
use eframe::egui::{self, pos2, vec2, Color32, Pos2, Stroke, Vec2};
use std::{f32::consts::TAU, path::PathBuf, sync::atomic::Ordering, time::{Duration, Instant}};

pub const TITLE: &str = "Gdra wheel";
/// Window side in points.
const SIZE: f32 = 380.0;
const HUB: f32 = 58.0;
const OUTER: f32 = 178.0;
/// Hover this long on a group to open it (SPEC §5.5 default 350 ms).
const DWELL: Duration = Duration::from_millis(350);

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

#[derive(Clone)]
pub enum Entry { Leaf(Descriptor), Group((&'static str, &'static str), Vec<Descriptor>) }

impl Entry {
    fn label(&self) -> &str { match self { Self::Leaf(d) => pick(d.label.0, d.label.1), Self::Group(g, _) => pick(g.0, g.1) } }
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
}

impl Default for Wheel {
    fn default() -> Self {
        Self { open: false, drag: false, anchor: (0, 0), mode: Mode::Convert, files: None, sub: None, hover: Hit::Outside, hover_since: Instant::now(), drag_ended: None }
    }
}

/// What the user picked; the app runs it.
pub struct Pick { pub op: Descriptor, pub files: FileContext }

impl Wheel {
    pub fn open(&mut self, x: i32, y: i32, drag: bool, files: Vec<PathBuf>) {
        *self = Self { open: true, drag, anchor: (x, y), mode: self.mode, ..Default::default() };
        if !files.is_empty() { self.files = Some(FileContext::new(files)); }
        if self.drag { self.mode = Mode::Convert; }
        platform::WHEEL_OPEN.store(true, Ordering::Relaxed);
    }
    pub fn cycle(&mut self) { if self.open { self.mode = self.mode.next(); self.sub = None; } }
    pub fn drag_ended(&mut self) { if self.open && self.drag { self.drag_ended = Some(Instant::now()); } }
    pub fn close(&mut self) { self.open = false; platform::WHEEL_OPEN.store(false, Ordering::Relaxed); }

    fn ring(&self) -> (Vec<Entry>, Option<&'static str>) {
        let root = entries(self.mode, self.files.as_ref());
        match self.sub.and_then(|i| root.get(i).cloned()) {
            Some(Entry::Group(g, v)) => (v.into_iter().map(Entry::Leaf).collect(), Some(pick(g.0, g.1))),
            _ => (root, None),
        }
    }

    /// Draws the wheel while open; returns an operation when one is chosen.
    pub fn show(&mut self, root: &egui::Context) -> Option<Pick> {
        if !self.open { return None; }
        let mut picked = None;
        let guess = root.pixels_per_point();
        let builder = egui::ViewportBuilder::default().with_title(TITLE).with_inner_size([SIZE, SIZE]).with_resizable(false)
            .with_decorations(false).with_transparent(true).with_always_on_top().with_taskbar(false)
            .with_active(!self.drag).with_drag_and_drop(true)
            .with_position(pos2(self.anchor.0 as f32 / guess - SIZE / 2.0, self.anchor.1 as f32 / guess - SIZE / 2.0));
        root.show_viewport_immediate(egui::ViewportId::from_hash_of("gdra-wheel"), builder, |ctx, _| {
            picked = self.frame(ctx);
        });
        if self.open { root.request_repaint_after(Duration::from_millis(16)); }
        picked
    }

    fn frame(&mut self, ctx: &egui::Context) -> Option<Pick> {
        let ppp = platform::place(TITLE, self.anchor.0, self.anchor.1, SIZE).unwrap_or(ctx.pixels_per_point());
        let center = pos2(SIZE / 2.0, SIZE / 2.0);
        let cursor = platform::cursor_in(TITLE).map(|(x, y)| pos2(x / ppp, y / ppp)).or_else(|| ctx.pointer_hover_pos()).unwrap_or(center);
        let (hovered, dropped, clicked, escape, close) = ctx.input(|i| (
            i.raw.hovered_files.iter().filter_map(|f| f.path.clone()).collect::<Vec<_>>(),
            i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect::<Vec<_>>(),
            i.pointer.primary_clicked(), i.key_pressed(egui::Key::Escape), i.viewport().close_requested()));
        if self.drag && self.files.is_none() && !hovered.is_empty() { self.files = Some(FileContext::new(hovered)); }

        let (ring, title) = self.ring();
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
            let files = FileContext::new(dropped);
            if let Hit::Segment(i) = h { picked = choose(ring.get(i), Some(files)); }
            self.close();
        } else if clicked && !self.drag {
            match h {
                Hit::Segment(i) => match ring.get(i) {
                    Some(Entry::Group(..)) => self.sub = Some(i),
                    e => { picked = choose(e, self.files.clone()); if picked.is_some() { self.close(); } }
                },
                Hit::Center if self.sub.is_some() => self.sub = None,
                _ => self.close(),
            }
        } else if dwelled && self.drag {
            match h {
                Hit::Segment(i) if self.sub.is_none() && matches!(ring.get(i), Some(Entry::Group(..))) => { self.sub = Some(i); self.hover = Hit::Outside; }
                Hit::Center if self.sub.is_some() => { self.sub = None; self.hover = Hit::Outside; }
                _ => {}
            }
        }
        // The drag ended somewhere else: no drop arrives, so give up.
        if self.drag_ended.is_some_and(|t| t.elapsed() > Duration::from_millis(500)) { self.close(); }

        self.paint(ctx, center, &ring, title, h);
        picked
    }

    fn paint(&self, ctx: &egui::Context, c: Pos2, ring: &[Entry], title: Option<&str>, h: Hit) {
        let p = ctx.layer_painter(egui::LayerId::background());
        let band = OUTER - HUB - 8.0;
        let mid = HUB + 4.0 + band / 2.0;
        p.circle_filled(c, OUTER + 2.0, theme::surface().gamma_multiply(0.96));
        p.circle_stroke(c, OUTER + 2.0, Stroke::new(1.0, theme::border()));
        let n = ring.len().max(1);
        let gap = 0.03;
        for (i, e) in ring.iter().enumerate() {
            let a0 = mid_angle(i, n) - TAU / n as f32 / 2.0 + gap;
            let a1 = mid_angle(i, n) + TAU / n as f32 / 2.0 - gap;
            let hot = h == Hit::Segment(i);
            let fill = if hot { theme::green() } else { theme::surface_alt() };
            let pts: Vec<Pos2> = (0..=24).map(|k| polar(c, a0 + (a1 - a0) * k as f32 / 24.0, mid)).collect();
            p.add(egui::Shape::line(pts, Stroke::new(band, fill)));
            let color = if hot { Color32::WHITE } else { theme::fg() };
            let galley = p.layout(e.label().to_string(), theme::bold_font(13.0), color, band * 0.9);
            let at = polar(c, mid_angle(i, n), mid);
            p.galley(at - galley.size() / 2.0, galley, color);
            if matches!(e, Entry::Group(..)) {
                // Dots mark a submenu (opens after a short hover, or on click).
                for k in [-1.0f32, 0.0, 1.0] { p.circle_filled(polar(c, mid_angle(i, n) + k * 0.05, OUTER - 10.0), 2.0, color); }
            }
        }
        p.circle_filled(c, HUB, if h == Hit::Center { theme::surface_alt() } else { theme::bg() });
        p.circle_stroke(c, HUB, Stroke::new(1.5, theme::green()));
        let count = self.files.as_ref().map(|f| f.items.len());
        let top = title.unwrap_or(pick(self.mode.label().0, self.mode.label().1));
        p.text(c - vec2(0.0, 14.0), egui::Align2::CENTER_CENTER, top, theme::bold_font(14.0), theme::fg());
        let sub = match (count, self.sub.is_some()) {
            (_, true) => tr("centre: back", "giữa: quay lại").to_string(),
            (Some(n), _) => format!("{n} {}", tr("item(s)", "mục")),
            (None, _) if !self.drag => tr("Copy files first", "Hãy Ctrl+C file").to_string(),
            _ => tr("Shift: next mode", "Shift: đổi chế độ").to_string(),
        };
        p.text(c + vec2(0.0, 8.0), egui::Align2::CENTER_CENTER, sub, egui::FontId::proportional(11.0), theme::fg_muted());
        if ring.is_empty() {
            p.text(c + vec2(0.0, HUB + 40.0), egui::Align2::CENTER_CENTER, tr("Nothing fits these files", "Không có thao tác phù hợp"),
                egui::FontId::proportional(12.0), theme::fg_muted());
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
        // Every direction lands in a valid segment.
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
}
