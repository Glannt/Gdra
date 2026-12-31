//! Draws the wheel, 400 DIPs square, from its state and the time. Order: particles, disc, items, what sits on the rim,
//! hub, and all texts last, so no decoration ever covers one.
use super::{canvas::{Canvas, Color, Pt, Rect}, i18n::Lang, text::{Align, Overflow, Style}, theme::Theme, wheel::{GROW, HUB, Hit, RIM, Switch, Wheel}};
use std::{f32::consts::{PI, TAU}, time::Instant};
use tiny_skia::PathBuilder;

pub const SIZE: f32 = 400.0;
const MIDDLE: Pt = Pt { x: SIZE / 2.0, y: SIZE / 2.0 };
/// Where items begin, a little outside the hub.
const INNER: f32 = 65.0;
/// Labels lie on this circle.
const LABELS: f32 = 120.5;
const WIDEST_LABEL: f32 = 101.0;

/// `c` should be scaled by `zoom` around the middle.
pub fn paint(c: &mut Canvas, w: &Wheel, theme: &Theme, lang: Lang, now: Instant) {
    let (_, came) = w.progress(now);
    let t = now.saturating_duration_since(w.opened).as_secs_f32();
    let item = w.config.season.map_or(theme.wheel_item, |s| { let (color, part) = s.tint(); theme.wheel_item.mix(color, part) });

    if let Some(s) = w.config.season { s.paint_behind(c, t, w.config.motion); }
    c.dot(MIDDLE, 2.0 * (RIM + 2.0), theme.wheel_back);
    if w.ring.is_empty() {
        c.dot(MIDDLE, 2.0 * RIM, item);
        c.dot(MIDDLE, 2.0 * INNER, theme.wheel_back);
    }

    // The next mode turns into its place; a group grows out of the hub while its labels rise.
    let (turn, rim, low) = match w.switch { Switch::Turn => ((came - 1.0) * PI / 12.0, RIM, 0.0), Switch::Rise => (0.0, INNER + (RIM - INNER) * came, (1.0 - came) * 10.0) };
    let step = TAU / w.ring.len().max(1) as f32;
    let hot = |i| w.hover == Hit::Item(i);
    for (i, entry) in w.ring.iter().enumerate() {
        let (a, r) = (i as f32 * step + turn, rim + if hot(i) { GROW } else { 0.0 });
        if hot(i) { wedge(c, a, step, r + 1.0, 0.0, theme.wheel_back); } // the line around it goes beyond the disc
        wedge(c, a, step, r - 1.0, 1.0, if hot(i) { theme.accent } else { item }.fade(came));
        if entry.is_group() { for d in [-0.04, 0.0, 0.04] { c.dot(polar(a + d, r - 10.0), 3.6, ink(theme, hot(i)).fade(came)); } }
    }
    if let Some(s) = w.config.season { s.paint_rim(c, t, w.config.motion); }

    c.dot(MIDDLE, 2.0 * HUB, theme.wheel_hub);
    hub(c, w, theme, lang);
    let most = (2.0 * LABELS * (step.min(PI) / 2.0).sin() * 0.86).clamp(40.0, WIDEST_LABEL);
    for (i, entry) in w.ring.iter().enumerate() {
        let (at, color) = (polar(i as f32 * step + turn, LABELS), ink(theme, hot(i)).fade(came));
        let label = lang.pick(entry.label());
        let high = c.measure(label, Style::Caption, most).1;
        let top = at.y - (24.0 + high) / 2.0 + low;
        c.text(entry.icon().encode_utf8(&mut [0; 4]), Style::IconL, Rect::new(at.x - 10.0, top, 20.0, 20.0), Align::Center, Overflow::End, color);
        c.text(label, Style::Caption, Rect::new(at.x - most / 2.0, top + 24.0, most, high), Align::Center, Overflow::Wrap, color);
    }
    if w.ring.is_empty() {
        let text = w.empty(lang);
        let high = c.measure(text, Style::Caption, 200.0).1;
        c.text(text, Style::Caption, Rect::new(100.0, 296.0, 200.0, high), Align::Center, Overflow::Wrap, theme.text2);
    }
}

/// How large the wheel is while it opens.
pub fn zoom(w: &Wheel, now: Instant) -> f32 { 0.82 + 0.18 * w.progress(now).0 }

fn ink(theme: &Theme, hot: bool) -> Color { if hot { theme.on_accent } else { theme.text } }

fn hub(c: &mut Canvas, w: &Wheel, theme: &Theme, lang: Lang) {
    let (title, line) = w.hub(lang);
    // One for each ring that the key turns to.
    let modes = w.modes();
    let dots = w.group.is_none() && modes.len() > 1;
    let box_of = |y: f32, h: f32| Rect::new(MIDDLE.x - 54.0, y, 108.0, h);
    let high = |s: &str, style, c: &Canvas| if s.is_empty() { 0.0 } else { c.measure(s, style, 108.0).1 };
    let (first, second) = (high(title, Style::Strong, c), high(&line, Style::Caption, c));
    let top = MIDDLE.y - (first + second + if dots { 14.0 } else { 0.0 }) / 2.0;
    c.text(title, Style::Strong, box_of(top, first), Align::Center, Overflow::Wrap, theme.text);
    c.text(&line, Style::Caption, box_of(top + first, second), Align::Center, Overflow::Wrap, theme.text2);
    if !dots { return; }
    let (mut x, y) = (MIDDLE.x - (18.0 + 11.0 * (modes.len() - 1) as f32) / 2.0, top + first + second + 8.0);
    for mode in modes {
        let (wide, color) = if mode == w.mode { (18.0, theme.accent) } else { (6.0, theme.strong) };
        c.fill(Rect::new(x, y, wide, 6.0), 3.0, color);
        x += wide + 5.0;
    }
}

fn polar(a: f32, r: f32) -> Pt { Pt { x: MIDDLE.x + a.sin() * r, y: MIDDLE.y - a.cos() * r } }

/// The item around angle `a`, `step` wide, out to `r`. `gap`: this much stays free at its sides and at the hub. One that
/// goes all around has no sides.
fn wedge(c: &mut Canvas, a: f32, step: f32, r: f32, gap: f32, color: Color) {
    let inner = INNER + gap;
    if r <= inner { return; }
    let half = |r: f32| step / 2.0 - if step < TAU { gap / r } else { 0.0 };
    let mut b = PathBuilder::new();
    let from = polar(a - half(r), r);
    b.move_to(from.x, from.y);
    arc(&mut b, r, a - half(r), a + half(r));
    let to = polar(a + half(inner), inner);
    b.line_to(to.x, to.y);
    arc(&mut b, inner, a + half(inner), a - half(inner));
    b.close();
    if let Some(p) = b.finish() { c.path(&p, color); }
}

/// Goes on from the point at `from` along the circle to `to`.
fn arc(b: &mut PathBuilder, r: f32, from: f32, to: f32) {
    let n = ((to - from).abs() / (PI / 4.0)).ceil().max(1.0);
    let part = (to - from) / n;
    let k = 4.0 / 3.0 * (part / 4.0).tan() * r;
    for i in 0..n as u32 {
        let (a0, a1) = (from + part * i as f32, from + part * (i + 1) as f32);
        let (p0, p1) = (polar(a0, r), polar(a1, r));
        b.cubic_to(p0.x + a0.cos() * k, p0.y + a0.sin() * k, p1.x - a1.cos() * k, p1.y - a1.sin() * k, p1.x, p1.y);
    }
}
