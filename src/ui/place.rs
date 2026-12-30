//! Where a window opens: in the middle, where it was, or beside the pointer, always within reach on a monitor. Only
//! numbers; `window` moves the windows.
use crate::{domain::settings::Window as Saved, win::system::Monitor};
use windows::Win32::Foundation::RECT;

pub fn width(r: RECT) -> i32 { r.right - r.left }
pub fn height(r: RECT) -> i32 { r.bottom - r.top }

/// Windows draws no border at the left, right and bottom, but counts these pixels: a window at the screen edge lies a
/// little outside.
const BORDER: f32 = 8.0;

/// The saved place if its title bar can be reached there, else `size` in the middle of the primary monitor. Never
/// larger than the monitor, never beyond its edges.
pub fn place(saved: Option<Saved>, size: (f32, f32), min: (f32, f32), monitors: &[Monitor]) -> RECT {
    let px = |v: f32, s: f32| (v * s).round() as i32;
    let shown = |s: &Saved, m: &Monitor| {
        let title = RECT { left: s.x, top: s.y, right: s.x + px(s.w, s.scale), bottom: s.y + px(32.0, s.scale) };
        let seen = (title.right.min(m.work.right) - title.left.max(m.work.left)).max(0) as i64 * (title.bottom.min(m.work.bottom) - title.top.max(m.work.top)).max(0) as i64;
        // Enough to take it with the mouse.
        if seen >= px(100.0, m.scale) as i64 * px(16.0, m.scale) as i64 { seen } else { 0 }
    };
    let best = saved.and_then(|s| monitors.iter().map(|m| (shown(&s, m), m)).filter(|x| x.0 > 0).max_by_key(|x| x.0).map(|x| (s, x.1)));
    let fit = |v: f32, least: f32, most: i32, scale: f32| px(v.max(least), scale).min(most);
    match (best, monitors.iter().find(|m| m.primary).or(monitors.first())) {
        (Some((s, m)), _) => {
            let border = px(BORDER, m.scale);
            // The size is in DIPs, so it stays the same when the scale was changed meanwhile.
            let (w, h) = (fit(s.w, min.0, width(m.work) + 2 * border, m.scale), fit(s.h, min.1, height(m.work) + border, m.scale));
            let left = s.x.min(m.work.right + border - w).max(m.work.left - border);
            let top = s.y.min(m.work.bottom + border - h).max(m.work.top);
            RECT { left, top, right: left + w, bottom: top + h }
        }
        (None, Some(m)) => {
            let (w, h) = (fit(size.0, min.0, width(m.work), m.scale), fit(size.1, min.1, height(m.work), m.scale));
            let (left, top) = (m.work.left + (width(m.work) - w) / 2, m.work.top + (height(m.work) - h) / 2);
            RECT { left, top, right: left + w, bottom: top + h }
        }
        (None, None) => RECT { left: 0, top: 0, right: px(size.0, 1.0), bottom: px(size.1, 1.0) },
    }
}

pub fn holds(m: &Monitor, (x, y): (i32, i32)) -> bool { let r = m.whole; x >= r.left && x < r.right && y >= r.top && y < r.bottom }

/// To the right of the pointer, or to its left when there is no room; all of it on this monitor.
pub fn beside((x, y): (i32, i32), (w, h): (i32, i32), m: &Monitor) -> RECT {
    let (work, gap) = (m.work, (16.0 * m.scale).round() as i32);
    let (w, h) = (w.min(width(work)), h.min(height(work)));
    let left = if x + gap + w <= work.right { x + gap } else { x - gap - w };
    let left = left.min(work.right - w).max(work.left);
    let top = (y - gap).min(work.bottom - h).max(work.top);
    RECT { left, top, right: left + w, bottom: top + h }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (1120.0, 700.0);
    const MIN: (f32, f32) = (640.0, 480.0);
    fn rect(left: i32, top: i32, w: i32, h: i32) -> RECT { RECT { left, top, right: left + w, bottom: top + h } }
    fn monitor(x: i32, w: i32, h: i32, scale: f32, primary: bool) -> Monitor { Monitor { whole: rect(x, 0, w, h), work: rect(x, 0, w, h - 48), scale, primary } }
    /// A laptop at 125 % to the right of the primary monitor.
    fn two() -> Vec<Monitor> { vec![monitor(1920, 1536, 864, 1.25, false), monitor(0, 1920, 1080, 1.0, true)] }
    fn at(x: i32, y: i32, w: f32, h: f32, scale: f32) -> Option<Saved> { Some(Saved { x, y, w, h, scale, maximized: false }) }

    #[test]
    fn the_first_time_it_is_in_the_middle_of_the_primary_monitor() {
        assert_eq!(place(None, SIZE, MIN, &two()), rect(400, 166, 1120, 700));
        assert_eq!(place(None, SIZE, MIN, &[monitor(0, 1366, 768, 1.5, true)]), rect(0, 0, 1366, 720), "never larger than the screen");
    }

    #[test]
    fn it_comes_back_where_it_was() {
        assert_eq!(place(at(100, 50, 900.0, 600.0, 1.0), SIZE, MIN, &two()), rect(100, 50, 900, 600));
        assert_eq!(place(at(2000, 40, 800.0, 600.0, 1.25), SIZE, MIN, &two()), rect(2000, 40, 1000, 750), "on the second monitor");
        assert_eq!(place(at(-8, 0, 900.0, 600.0, 1.0), SIZE, MIN, &two()), rect(-8, 0, 900, 600), "against the edge");
        assert_eq!(place(at(100, 50, 900.0, 600.0, 1.0), SIZE, MIN, &[monitor(0, 1920, 1080, 1.5, true)]), rect(100, 50, 1350, 900), "same size in DIPs after the scale changed");
    }

    #[test]
    fn a_file_opens_beside_the_pointer() {
        let m = &two()[1];
        assert_eq!(beside((300, 200), (480, 560), m), rect(316, 184, 480, 560));
        assert_eq!(beside((1800, 1000), (480, 560), m), rect(1304, 472, 480, 560), "to the left, and moved up");
        assert_eq!(beside((700, 0), (1300, 2000), m), rect(0, 0, 1300, 1032), "no room at either side");
        assert_eq!(beside((2000, 40), (600, 700), &two()[0]), rect(2020, 20, 600, 700), "on the other monitor");
        assert!(holds(m, (1919, 0)) && !holds(m, (1920, 0)));
    }

    #[test]
    fn a_place_that_is_gone_is_not_used() {
        let one = [monitor(0, 1920, 1080, 1.0, true)];
        for lost in [at(2000, 40, 800.0, 600.0, 1.25), at(0, -900, 800.0, 600.0, 1.0), at(1890, 40, 800.0, 600.0, 1.0)] { assert_eq!(place(lost, SIZE, MIN, &one), rect(400, 166, 1120, 700)); }
        assert_eq!(place(at(1700, 900, 800.0, 600.0, 1.0), SIZE, MIN, &one), rect(1128, 440, 800, 600), "partly outside is moved in");
        assert_eq!(place(at(0, 0, 5000.0, 10.0, 1.0), SIZE, MIN, &one), rect(-8, 0, 1936, 480), "size kept between the least and the monitor");
    }
}
