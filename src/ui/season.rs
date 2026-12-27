//! Seasonal look of the wheel: apricot blossoms (hoa mai) in spring, a red summer, maple leaves in autumn, a cap of snow
//! in winter. The place of a particle comes from its number and the time, so nothing is stored.
use super::canvas::{Canvas, Color, Pt};
use std::f32::consts::{PI, TAU};
use tiny_skia::{Path, PathBuilder};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Season { Spring, Summer, Autumn, Winter }

/// Side of the square the particles fall through.
const AREA: f32 = 400.0;
const MIDDLE: Pt = Pt { x: AREA / 2.0, y: AREA / 2.0 };
/// The rim the decoration sits on.
const RIM: f32 = super::wheel::RIM;

const GOLD: Color = Color::new(0xF6C426, 100);
const GOLD_DEEP: Color = Color::new(0xD67814, 100);
const LEAF: Color = Color::new(0x56A048, 100);
const SPARK: Color = Color::new(0xFF9A28, 100);
const SNOW: Color = Color::new(0xFAFCFF, 100);
const SNOW_SHADE: Color = Color::new(0x96B6D6, 100);
const MAPLE: [Color; 4] = [Color::new(0xD65424, 100), Color::new(0xE88C28, 100), Color::new(0xBE3428, 100), Color::new(0xA06230, 100)];

impl Season {
    /// For the setting `wheel_season`: 0 = off, 1 to 4 = spring to winter, 5 = that of the `month` (1 to 12), which is
    /// half a year off when `south` of the equator.
    pub fn of(setting: u32, month: u32, south: bool) -> Option<Self> {
        let n = match setting { 1..=4 => setting - 1, 5 => (month.clamp(1, 12) - 1 + if south { 6 } else { 0 }) % 12 / 3, _ => return None };
        Some([Self::Spring, Self::Summer, Self::Autumn, Self::Winter][n as usize])
    }

    /// Colour mixed into the items, and how much of it.
    pub fn tint(self) -> (Color, f32) {
        match self {
            Self::Spring => (Color::new(0xE8B923, 100), 0.14),
            Self::Summer => (Color::new(0xE0482B, 100), 0.18),
            Self::Autumn => (Color::new(0xD9822B, 100), 0.20),
            Self::Winter => (Color::new(0x78AADC, 100), 0.24),
        }
    }

    /// Particles and the glow of summer; the wheel is painted over them. `t`: seconds since it opened.
    pub fn paint_behind(self, c: &mut Canvas, t: f32, moving: bool) {
        if moving {
            match self {
                Self::Spring => for i in 0..14 { let (at, spin, fade) = drift(i, t, (24.0, 44.0), 16.0); blossom(c, at, 3.6, spin, fade); },
                Self::Summer => for i in 0..12 {
                    let (at, _, fade) = drift(i, t, (30.0, 55.0), 8.0);
                    c.dot(Pt { y: AREA - at.y, ..at }, 2.8 + 2.8 * noise(i, 7), SPARK.fade(fade)); // they rise
                },
                Self::Autumn => for i in 0..10 { let (at, spin, fade) = drift(i, t, (22.0, 40.0), 22.0); maple(c, at, 7.0 + 3.0 * noise(i, 6), spin, MAPLE[i as usize % 4].fade(fade)); },
                Self::Winter => for i in 0..26 {
                    let ((at, _, fade), d) = (drift(i, t, (18.0, 36.0), 12.0), 2.4 + 2.8 * noise(i, 6));
                    c.dot(at, d + 1.0, SNOW_SHADE.fade(fade)); // white alone is lost on a white page
                    c.dot(at, d, SNOW.fade(fade));
                },
            }
        }
        if self == Self::Summer { for (r, alpha) in [(191.0, 10), (186.0, 16), (181.0, 24)] { c.dot(MIDDLE, 2.0 * r, Color::new(0xF05028, alpha)); } }
    }

    /// What sits on the rim, over the edge of the items. `t` as above: blossoms grow when the wheel opens.
    pub fn paint_rim(self, c: &mut Canvas, t: f32, moving: bool) {
        match self {
            Self::Spring => for k in 0..14 {
                let (a, grown) = (k as f32 * TAU / 14.0 + 0.11, if moving { ((t - 0.04 * k as f32) / 0.45).clamp(0.0, 1.0) } else { 1.0 });
                if grown == 0.0 { continue; }
                let tip = polar(a, RIM + 10.0 * grown);
                let side = Pt { x: a.cos() * 0.7, y: a.sin() * 0.7 };
                let foot = polar(a, RIM - 1.0);
                shape(c, [Pt { x: foot.x - side.x, y: foot.y - side.y }, Pt { x: tip.x - side.x, y: tip.y - side.y }, Pt { x: tip.x + side.x, y: tip.y + side.y }, Pt { x: foot.x + side.x, y: foot.y + side.y }], LEAF);
                if k % 2 == 0 { blossom(c, tip, 4.2 * grown, a, 1.0); }
            },
            Self::Summer => {}
            Self::Autumn => for (a, color) in [-0.5, 0.0, 0.5].into_iter().zip(MAPLE) { maple(c, polar(a, RIM - 2.0), 9.0, a, color); },
            Self::Winter => { snow(c, 2.5, SNOW_SHADE); snow(c, 0.0, SNOW); }
        }
    }
}

/// A number from 0 to 1, always the same for particle `i` and purpose `k`.
fn noise(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA77).wrapping_add(0x27D4_EB2F);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65_535.0
}

/// Angle 0 is up, then clockwise.
fn polar(a: f32, r: f32) -> Pt { Pt { x: MIDDLE.x + a.sin() * r, y: MIDDLE.y - a.cos() * r } }

fn shape(c: &mut Canvas, points: impl IntoIterator<Item = Pt>, color: Color) {
    let mut b = PathBuilder::new();
    for p in points { if b.is_empty() { b.move_to(p.x, p.y) } else { b.line_to(p.x, p.y) } }
    b.close();
    let path: Option<Path> = b.finish();
    if let Some(p) = path { c.path(&p, color); }
}

/// Where a falling particle is, how far it turned, and how visible it is: it comes and goes softly.
fn drift(i: u32, t: f32, speed: (f32, f32), sway: f32) -> (Pt, f32, f32) {
    let span = AREA + 30.0;
    let d = (t * (speed.0 + (speed.1 - speed.0) * noise(i, 1)) + noise(i, 2) * span) % span;
    let x = noise(i, 3) * AREA + (t * (0.6 + noise(i, 4)) + i as f32).sin() * sway;
    let life = d / span;
    (Pt { x, y: d - 15.0 }, t * (0.8 + 1.6 * noise(i, 5)) + i as f32, (life * 6.0).min((1.0 - life) * 6.0).clamp(0.0, 1.0))
}

/// Five round petals and a deep orange heart.
fn blossom(c: &mut Canvas, at: Pt, size: f32, turn: f32, alpha: f32) {
    for k in 0..5 {
        let a = turn + k as f32 * TAU / 5.0;
        c.dot(Pt { x: at.x + a.cos() * size * 0.55, y: at.y + a.sin() * size * 0.55 }, size, GOLD.fade(alpha));
    }
    c.dot(at, size * 0.56, GOLD_DEEP.fade(alpha));
}

/// A leaf of five lobes, the middle one the longest.
fn maple(c: &mut Canvas, at: Pt, size: f32, turn: f32, color: Color) {
    const LOBES: [f32; 5] = [0.7, 0.95, 1.0, 0.95, 0.7];
    shape(c, (0..10).map(|k| {
        let (a, r) = (turn - PI / 2.0 + (k as f32 - 4.5) * PI / 5.5, if k % 2 == 0 { LOBES[k / 2] } else { 0.42 } * size);
        Pt { x: at.x + a.cos() * r, y: at.y + a.sin() * r }
    }), color);
}

/// Snow on the top of the rim, thinner to the sides, a little uneven. `down`: moved by this much.
fn snow(c: &mut Canvas, down: f32, color: Color) {
    const HALF: f32 = 80.0 * PI / 180.0;
    const N: i32 = 48;
    let edge = |k: i32, outer: bool| {
        let a = HALF * (2 * k - N) as f32 / N as f32;
        let w = (1.0 - (a / HALF).powi(2)).max(0.0);
        let p = polar(a, RIM + if outer { 15.0 * w.powf(0.8) + 1.6 * (a * 11.0).sin() * w } else { -4.0 * w });
        Pt { y: p.y + down, ..p }
    };
    shape(c, (0..=N).map(|k| edge(k, false)).chain((0..=N).rev().map(|k| edge(k, true))), color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_and_the_calendar_choose() {
        let auto = |month, south| Season::of(5, month, south).unwrap();
        assert_eq!([1, 3, 4, 6, 7, 9, 10, 12].map(|m| auto(m, false)), [Season::Spring, Season::Spring, Season::Summer, Season::Summer, Season::Autumn, Season::Autumn, Season::Winter, Season::Winter]);
        assert_eq!((auto(1, true), auto(7, true)), (Season::Autumn, Season::Spring), "half a year off in the south");
        assert_eq!((Season::of(0, 1, false), Season::of(2, 1, false), Season::of(9, 1, false)), (None, Some(Season::Summer), None));
    }

    #[test]
    fn particles_stay_near_the_window() {
        for i in 0..40 { for t in [0.0, 1.3, 77.7, 5000.0] {
            let (at, _, fade) = drift(i, t, (18.0, 55.0), 22.0);
            assert!(at.x > -25.0 && at.x < AREA + 25.0 && at.y >= -15.0 && at.y <= AREA + 15.0 && (0.0..=1.0).contains(&fade), "{at:?} {fade}");
        } }
    }
}
