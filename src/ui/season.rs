//! Seasonal look for the wheel: spring apricot blossoms (hoa mai), a hot red summer, autumn maple leaves and a
//! winter snow cap. Pure painting on top of the ring; hit-testing and layout never change. Particles are stateless
//! (position = f(index, time)), so nothing is stored and nothing grows while the wheel is open.
use eframe::egui::{self, epaint::Vertex, pos2, vec2, Color32, Mesh, Painter, Pos2, Stroke};
use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Season { Spring, Summer, Autumn, Winter }

/// 0 = off, 1–4 = spring…winter, 5 = follow the month.
pub static CHOICE: AtomicU8 = AtomicU8::new(5);
/// Settings chips, in display order: (value, (en, vi)).
pub const CHOICES: [(u8, (&str, &str)); 6] = [(0, ("Off", "Tắt")), (5, ("Auto", "Tự động")), (1, ("Spring", "Xuân")),
    (2, ("Summer", "Hạ")), (3, ("Autumn", "Thu")), (4, ("Winter", "Đông"))];

pub fn current() -> Option<Season> {
    match CHOICE.load(Ordering::Relaxed) {
        1 => Some(Season::Spring), 2 => Some(Season::Summer), 3 => Some(Season::Autumn), 4 => Some(Season::Winter),
        5 => Some(of_month(month_now(), crate::platform::southern_hemisphere())),
        _ => None,
    }
}

/// Months 1–3 spring, 4–6 summer, 7–9 autumn, 10–12 winter; six months on south of the equator.
pub fn of_month(m: u32, southern: bool) -> Season {
    let m = if southern { (m + 5) % 12 + 1 } else { m };
    match m { 1..=3 => Season::Spring, 4..=6 => Season::Summer, 7..=9 => Season::Autumn, _ => Season::Winter }
}

/// Month (1–12) on the PC's clock; UTC where the OS cannot tell.
fn month_now() -> u32 {
    if let Some(m) = crate::platform::local_month() { return m; }
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    month_of_days(days)
}

/// Civil month from days since 1970-01-01 (Howard Hinnant's algorithm).
fn month_of_days(days: i64) -> u32 {
    let z = days + 719_468;
    let doe = z - z.div_euclid(146_097) * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mp = (5 * (doe - (365 * yoe + yoe / 4 - yoe / 100)) + 2) / 153;
    (if mp < 10 { mp + 3 } else { mp - 9 }) as u32
}

impl Season {
    /// Colour mixed into the ring's sectors, and how much.
    pub fn tint(self) -> (Color32, f32) {
        match self {
            Season::Spring => (Color32::from_rgb(232, 185, 35), 0.14),
            Season::Summer => (Color32::from_rgb(224, 72, 43), 0.28),
            Season::Autumn => (Color32::from_rgb(217, 130, 43), 0.2),
            Season::Winter => (Color32::from_rgb(120, 170, 220), 0.24),
        }
    }
}

const GOLD: Color32 = Color32::from_rgb(246, 196, 38);
const GOLD_DEEP: Color32 = Color32::from_rgb(214, 120, 20);
const LEAF: Color32 = Color32::from_rgb(86, 160, 72);
const SNOW: Color32 = Color32::from_rgb(250, 252, 255);
const SNOW_SHADE: Color32 = Color32::from_rgb(150, 182, 214);
const MAPLE: [Color32; 4] = [Color32::from_rgb(214, 84, 36), Color32::from_rgb(232, 140, 40), Color32::from_rgb(190, 52, 40), Color32::from_rgb(160, 98, 48)];

/// Deterministic 0..1 noise for particle `i`, channel `k`.
fn rnd(i: u32, k: u32) -> f32 {
    let mut x = i.wrapping_mul(0x9E37_79B1) ^ k.wrapping_mul(0x85EB_CA77).wrapping_add(0x27D4_EB2F);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65_535.0
}

fn polar(c: Pos2, a: f32, r: f32) -> Pos2 { c + vec2(a.sin(), -a.cos()) * r }

/// Filled star-shaped polygon (every point visible from `centre`) as a triangle fan.
fn fan(p: &Painter, centre: Pos2, pts: &[Pos2], color: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(centre, color);
    for q in pts { m.colored_vertex(*q, color); }
    let n = pts.len() as u32;
    for k in 0..n { m.add_triangle(0, 1 + k, 1 + (k + 1) % n); }
    p.add(m);
}

fn ellipse(at: Pos2, rx: f32, ry: f32, rot: f32) -> Vec<Pos2> {
    let (s, c) = rot.sin_cos();
    (0..10).map(|k| {
        let a = k as f32 * TAU / 10.0;
        let (x, y) = (a.cos() * rx, a.sin() * ry);
        at + vec2(x * c - y * s, x * s + y * c)
    }).collect()
}

/// Five round yellow petals and a deep orange heart: hoa mai.
fn blossom(p: &Painter, at: Pos2, size: f32, rot: f32, alpha: f32) {
    for k in 0..5 {
        let a = rot + k as f32 * TAU / 5.0;
        p.circle_filled(at + vec2(a.cos(), a.sin()) * size * 0.55, size * 0.5, GOLD.gamma_multiply(alpha));
    }
    p.circle_filled(at, size * 0.28, GOLD_DEEP.gamma_multiply(alpha));
}

/// Simplified maple leaf: five lobes (the middle one longest) and a short stem.
fn maple(p: &Painter, at: Pos2, size: f32, rot: f32, color: Color32) {
    let lobes = [0.7, 0.95, 1.0, 0.95, 0.7];
    let pts: Vec<Pos2> = (0..10).map(|k| {
        let a = rot - PI / 2.0 + (k as f32 - 4.5) * PI / 5.5;
        let r = if k % 2 == 0 { size * lobes[k / 2] } else { size * 0.42 };
        at + vec2(a.cos(), a.sin()) * r
    }).collect();
    fan(p, at, &pts, color);
    let down = vec2((rot + PI / 2.0).cos(), (rot + PI / 2.0).sin());
    p.line_segment([at, at + down * size * 0.9], Stroke::new(1.0, color));
}

/// A particle falling (`up` = rising) through the 0..`area` square, swaying sideways.
/// Returns its position, a spin angle and its opacity (fades in at the top and out at the bottom).
fn drift(i: u32, t: f32, area: f32, speed: (f32, f32), sway: f32, up: bool) -> (Pos2, f32, f32) {
    let v = speed.0 + (speed.1 - speed.0) * rnd(i, 1);
    let span = area + 30.0;
    let d = (t * v + rnd(i, 2) * span) % span;
    let y = if up { area + 15.0 - d } else { d - 15.0 };
    let x = rnd(i, 3) * area + (t * (0.6 + rnd(i, 4)) + i as f32).sin() * sway;
    let life = (d / span).clamp(0.0, 1.0);
    let fade = (life * 6.0).min(1.0).min((1.0 - life) * 6.0);
    (pos2(x, y), t * (0.8 + 1.6 * rnd(i, 5)) + i as f32, fade)
}

/// Behind the ring: the summer heat halo.
pub fn paint_back(p: &Painter, c: Pos2, r: f32, s: Season, alpha: f32, t: f32) {
    if s != Season::Summer { return; }
    let pulse = 0.8 + 0.2 * (t * 2.2).sin();
    let mut m = Mesh::default();
    let (inner, outer) = (Color32::from_rgba_unmultiplied(240, 80, 40, (120.0 * alpha * pulse) as u8), Color32::TRANSPARENT);
    let n = 72u32;
    for k in 0..=n {
        let a = k as f32 * TAU / n as f32;
        m.vertices.push(Vertex { pos: polar(c, a, r - 2.0), uv: egui::epaint::WHITE_UV, color: inner });
        m.vertices.push(Vertex { pos: polar(c, a, r + 16.0), uv: egui::epaint::WHITE_UV, color: outer });
    }
    for k in 0..n { let b = 2 * k; m.add_triangle(b, b + 1, b + 2); m.add_triangle(b + 1, b + 3, b + 2); }
    p.add(m);
}

/// Over the ring (under the hub): rim decorations and moving particles. `since_open` drives the spring growth,
/// `t` the particles; `moving` is false with reduced motion (decorations stay, particles stop).
pub fn paint_front(p: &Painter, c: Pos2, r: f32, s: Season, alpha: f32, since_open: f32, t: f32, moving: bool, area: f32) {
    let t = if moving { t } else { 0.0 };
    let grow = |k: u32| if moving { ((since_open - 0.04 * k as f32) / 0.45).clamp(0.0, 1.0) } else { 1.0 };
    match s {
        Season::Spring => {
            // Sprouts and blossoms growing out of the rim.
            for k in 0..14u32 {
                let a = k as f32 * TAU / 14.0 + 0.11;
                let g = grow(k);
                if g <= 0.0 { continue; }
                let tip = polar(c, a, r + 10.0 * g);
                p.line_segment([polar(c, a, r - 1.0), tip], Stroke::new(1.4, LEAF.gamma_multiply(alpha)));
                let mid = polar(c, a, r + 5.0 * g);
                for side in [-1.0f32, 1.0] {
                    // Two leaves either side of the stem, along the rim's tangent.
                    let leaf = mid + vec2(a.cos(), a.sin()) * side * 3.0 * g;
                    fan(p, leaf, &ellipse(leaf, 3.2 * g, 1.4 * g, a + side * 0.5), LEAF.gamma_multiply(alpha));
                }
                if k % 2 == 0 { blossom(p, tip, 4.2 * g, a, alpha); }
            }
            // Petals resting on the top of the ring.
            for k in 0..6u32 {
                let a = -0.7 + 1.4 * rnd(k, 9);
                fan(p, polar(c, a, r - 3.0), &ellipse(polar(c, a, r - 3.0), 3.2, 2.0, a + rnd(k, 8) * 2.0), GOLD.gamma_multiply(alpha * 0.95));
            }
            if moving {
                for i in 0..14u32 {
                    let (at, spin, fade) = drift(i, t, area, (24.0, 44.0), 16.0, false);
                    let a = alpha * fade;
                    if i % 4 == 0 { blossom(p, at, 3.6, spin, a); } else { fan(p, at, &ellipse(at, 3.4, 2.0, spin), GOLD.gamma_multiply(a)); }
                }
            }
        }
        Season::Summer => {
            if moving {
                for i in 0..12u32 {
                    let (at, _, fade) = drift(i, t, area, (30.0, 55.0), 8.0, true);
                    let hot = Color32::from_rgb(255, (120.0 + 90.0 * rnd(i, 6)) as u8, 40);
                    p.circle_filled(at, 1.4 + 1.4 * rnd(i, 7), hot.gamma_multiply(alpha * fade * 0.9));
                }
            }
        }
        Season::Autumn => {
            for k in 0..3u32 {
                let a = -0.5 + 0.5 * k as f32;
                maple(p, polar(c, a, r - 2.0), 9.0, a + 0.4 * (k as f32 - 1.0), MAPLE[k as usize].gamma_multiply(alpha));
            }
            if moving {
                for i in 0..10u32 {
                    let (at, spin, fade) = drift(i, t, area, (22.0, 40.0), 22.0, false);
                    maple(p, at, 7.0 + 3.0 * rnd(i, 6), spin, MAPLE[(i % 4) as usize].gamma_multiply(alpha * fade));
                }
            }
        }
        Season::Winter => {
            snow_cap(p, c, r, alpha);
            if moving {
                for i in 0..26u32 {
                    let (at, spin, fade) = drift(i, t, area, (18.0, 36.0), 12.0, false);
                    let size = 1.2 + 2.0 * rnd(i, 6);
                    let col = SNOW.gamma_multiply(alpha * fade * 0.95);
                    if size > 2.6 {
                        for k in 0..3 {
                            let d = vec2((spin + k as f32 * PI / 3.0).cos(), (spin + k as f32 * PI / 3.0).sin()) * size * 1.4;
                            p.line_segment([at - d, at + d], Stroke::new(1.0, col));
                        }
                    } else {
                        p.circle_filled(at, size, col);
                    }
                }
            }
        }
    }
}

/// Snow piled on the top of the ring: thickest at the top, thinning to nothing at ±80°, a little lumpy.
fn snow_cap(p: &Painter, c: Pos2, r: f32, alpha: f32) {
    let span = 80f32.to_radians();
    let n = 48u32;
    let band = |lift: f32, color: Color32| {
        let mut m = Mesh::default();
        for k in 0..=n {
            let a = -span + 2.0 * span * k as f32 / n as f32;
            let w = (1.0 - (a / span).powi(2)).max(0.0);
            let thick = (15.0 * w.powf(0.8) + 1.6 * (a * 11.0).sin() * w).max(0.0);
            let col = color.gamma_multiply(alpha);
            m.vertices.push(Vertex { pos: polar(c, a, r - 4.0 * w) + vec2(0.0, lift), uv: egui::epaint::WHITE_UV, color: col });
            m.vertices.push(Vertex { pos: polar(c, a, r + thick) + vec2(0.0, lift), uv: egui::epaint::WHITE_UV, color: col });
        }
        for k in 0..n { let b = 2 * k; m.add_triangle(b, b + 1, b + 2); m.add_triangle(b + 1, b + 3, b + 2); }
        p.add(m);
    };
    band(2.5, SNOW_SHADE);
    band(0.0, SNOW);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_and_seasons() {
        assert_eq!(month_of_days(0), 1); // 1970-01-01
        assert_eq!(month_of_days(20_454), 1); // 2026-01-01
        assert_eq!(month_of_days(20_454 + 31 + 28), 3); // 2026-03-01
        assert_eq!(month_of_days(20_818), 12); // 2026-12-31
        assert_eq!(month_of_days(20_819), 1); // 2027-01-01
        assert_eq!(of_month(1, false), Season::Spring);
        assert_eq!(of_month(3, false), Season::Spring);
        assert_eq!(of_month(4, false), Season::Summer);
        assert_eq!(of_month(9, false), Season::Autumn);
        assert_eq!(of_month(12, false), Season::Winter);
        assert_eq!(of_month(1, true), Season::Autumn, "south of the equator the year is six months on");
        assert_eq!(of_month(7, true), Season::Spring);
    }

    #[test]
    fn particles_stay_near_the_window() {
        for i in 0..40 {
            for t in [0.0, 1.3, 77.7, 5000.0] {
                let (at, _, fade) = drift(i, t, 400.0, (20.0, 50.0), 15.0, i % 2 == 0);
                assert!(at.x > -20.0 && at.x < 420.0 && at.y >= -20.0 && at.y <= 420.0, "{at:?}");
                assert!((0.0..=1.0).contains(&fade));
            }
        }
    }
}
