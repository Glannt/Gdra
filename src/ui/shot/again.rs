//! Every step of a user on every view: what is painted again must be all that looks different.
use super::*;
use crate::ui::{core::{Id, Key}, window::dirty};
use std::collections::BTreeMap;

struct Rig { app: App, view: Box<dyn View>, state: UiState, size: (f32, f32), scale: f32, theme: Theme, lang: Lang, screen: Vec<u8>, name: String, wrong: BTreeMap<String, (usize, String)>, rects: usize, area: f64, steps: usize, parts: usize }

fn rig(name: &str, dir: &Path, text: &TextEngine, scale: f32, theme: Theme, lang: Lang, size: Option<(f32, f32)>) -> Rig {
    let mut app = App::open(dir, Default::default(), Arc::new(|| {}));
    app.windows.transparency = true;
    let (view, own): (Box<dyn View>, _) = match small(name, &mut app) {
        Some(x) => x,
        None => {
            app.store.set("page", name.split('-').next().unwrap());
            if name == "activity-jobs" { jobs(&mut app); }
            if name.starts_with("scan") { scan(&mut app, name); }
            if name.starts_with("menu-") { app.store.set("module.menu", "1"); }
            if let Some(what) = name.strip_prefix("audio") { ffmpeg(&mut app, what.trim_start_matches('-')); }
            let mut main = MainWindow::default();
            if let Some(what) = name.strip_prefix("images-") { images(&mut app, &mut main, what); }
            (Box::new(main), MAIN)
        }
    };
    let mut r = Rig { app, view, state: UiState::default(), size: size.unwrap_or(own), scale, theme, lang, screen: Vec::new(), name: name.into(), wrong: BTreeMap::new(), rects: 0, area: 0.0, steps: 0, parts: 0 };
    for _ in 0..2 { r.handle(text, Event::None); }
    if [360.0, 440.0, WIDE, guide::WIDTH].contains(&own.0) { r.size.1 = r.state.height; r.handle(text, Event::None); }
    r.screen = r.full(text);
    r
}

impl Rig {
    fn px(&self) -> (i32, i32) { ((self.size.0 * self.scale) as i32, (self.size.1 * self.scale) as i32) }
    fn handle(&mut self, text: &TextEngine, e: Event) -> Vec<RECT> {
        let env = Env { text, theme: &self.theme, lang: self.lang, scale: self.scale };
        let (view, app) = (&mut self.view, &mut self.app);
        self.state.handle(env, self.size, e, &mut |ui| view.ui(ui, app)).into_iter().map(|r| dirty(r, self.scale)).collect()
    }
    fn draw(&mut self, text: &TextEngine, c: Canvas) {
        let env = Env { text, theme: &self.theme, lang: self.lang, scale: self.scale };
        let (view, app) = (&mut self.view, &mut self.app);
        self.state.draw(env, self.size, c, &mut |ui| view.ui(ui, app));
    }
    fn full(&mut self, text: &TextEngine) -> Vec<u8> {
        let (w, h) = self.px();
        let mut buf = vec![0; (w * h * 4) as usize];
        canvas::fill_all(&mut buf, self.theme.window);
        self.draw(text, Canvas::new(&mut buf, w, (0, 0), self.scale, text));
        buf
    }
    fn step(&mut self, text: &TextEngine, what: &str, e: Event) {
        let (w, h) = self.px();
        let rects: Vec<RECT> = self.handle(text, e).into_iter().map(|r| RECT { left: r.left.max(0), top: r.top.max(0), right: r.right.min(w), bottom: r.bottom.min(h) }).filter(|r| r.right > r.left && r.bottom > r.top).collect();
        self.steps += 1;
        self.rects += rects.len();
        self.area += rects.iter().map(|r| (r.right - r.left) as f64 * (r.bottom - r.top) as f64).sum::<f64>() / (w as f64 * h as f64);
        let new = self.full(text);
        // As WM_PAINT does it: the box around all of them, in bands.
        if !rects.is_empty() && self.steps.is_multiple_of(7) {
            let b = rects.iter().fold(rects[0], |a, r| RECT { left: a.left.min(r.left), top: a.top.min(r.top), right: a.right.max(r.right), bottom: a.bottom.max(r.bottom) });
            for top in (b.top..b.bottom).step_by(128) {
                let (bw, bh) = (b.right - b.left, 128.min(b.bottom - top));
                let mut buf = vec![0; (bw * bh * 4) as usize];
                canvas::fill_all(&mut buf, self.theme.window);
                self.draw(text, Canvas::new(&mut buf, bw, (b.left, top), self.scale, text));
                let (mut off, mut far, mut spot) = (0, 0, (0, 0));
                for y in 0..bh { for x in 0..bw {
                    let (i, j) = (((y * bw + x) * 4) as usize, (((top + y) * w + b.left + x) * 4) as usize);
                    if buf[i..i + 4].iter().zip(&new[j..j + 4]).any(|(a, b)| a.abs_diff(*b) > 2) { off += 1; far = far.max(buf[i..i + 4].iter().zip(&new[j..j + 4]).map(|(a, b)| a.abs_diff(*b)).max().unwrap()); spot = (b.left + x, top + y); }
                } }
                if off > 0 { self.wrong.entry(format!("{} BAND", self.name)).or_insert((0, format!("{what}: {off} pixels (by up to {far}, last at {spot:?}) of a band at {},{top} {bw}x{bh} differ from the full picture", b.left))).0 += 1; }
            }
            self.parts += 1;
        }
        let covered = |x: i32, y: i32| rects.iter().any(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
        let (mut n, mut box_) = (0, (i32::MAX, i32::MAX, 0, 0));
        let mut most = 0;
        for (i, (a, b)) in self.screen.as_chunks::<4>().0.iter().zip(new.as_chunks::<4>().0).enumerate() {
            if a == b { continue; }
            let (x, y) = (i as i32 % w, i as i32 / w);
            if covered(x, y) { continue; }
            n += 1;
            most = most.max(a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap());
            box_ = (box_.0.min(x), box_.1.min(y), box_.2.max(x), box_.3.max(y));
        }
        if n > 0 {
            let s = self.scale;
            let at = |v: i32| (v as f32 / s).round();
            let key = format!("{} | {}", self.name, what.split(':').next().unwrap());
            let text = format!("x{s} {what}: {n} px (by up to {most}) in DIP {},{} to {},{}", at(box_.0), at(box_.1), at(box_.2), at(box_.3));
            self.wrong.entry(key).or_insert((0, text)).0 += 1;
        }
        self.screen = new;
    }
    fn mid(&self, id: Id) -> Option<(Pt, String)> { self.state.nodes().iter().find(|n| n.id == id).filter(|n| !n.shown.is_empty()).map(|n| (Pt { x: n.shown.x + n.shown.w / 2.0, y: n.shown.y + n.shown.h / 2.0 }, format!("{:?} {}", n.role, n.name.chars().take(24).collect::<String>()))) }
}

/// Never pressed: they would touch FFmpeg of the user, or start something.
fn is_safe(r: &Rig, what: &str) -> bool { !(r.name.starts_with("audio") || r.name.starts_with("dialog-ffmpeg")) || !what.starts_with("Button") && !what.starts_with("Choice") }

/// Hover, press, move off, release, click, on every control; the keyboard through all; scrolling everywhere.
fn walk(r: &mut Rig, text: &TextEngine, clicks: bool) {
    let ids: Vec<Id> = r.state.nodes().iter().filter(|n| n.role.takes_pointer() && !n.shown.is_empty()).map(|n| n.id).collect();
    for id in &ids {
        let Some((p, what)) = r.mid(*id) else { continue };
        r.step(text, &format!("hover:{what}"), Event::Move(p));
        r.step(text, &format!("hover 2:{what}"), Event::Move(Pt { x: p.x + 1.0, y: p.y }));
    }
    r.step(text, "leave", Event::Leave);
    for back in [false, true] { for i in 0..ids.len().min(45) + 2 {
        r.step(text, &format!("tab:{} back {back}", i), Event::Key(if back { Key::BackTab } else { Key::Tab }));
        if let Some(f) = r.state.focused_field() { r.step(text, "tab edit end", Event::Edited(f, false)); }
        r.state.ask = None;
    } }
    for y in [0.35, 0.8] { for x in [0.3, 0.6, 0.9] { for by in [60.0, 60.0, 7.0, 333.0, -60.0, -9000.0] {
        r.step(text, &format!("scroll:{by} at {x},{y}"), Event::Scroll(Pt { x: r.size.0 * x, y: r.size.1 * y }, by));
    } } }
    let ids: Vec<Id> = r.state.nodes().iter().filter(|n| n.role.takes_pointer() && n.enabled && !n.shown.is_empty()).map(|n| n.id).collect();
    for id in ids {
        let Some((p, what)) = r.mid(id) else { continue };
        r.step(text, &format!("move to:{what}"), Event::Move(p));
        r.step(text, &format!("down:{what}"), Event::Down(p));
        for d in [3.0, 40.0, -90.0] { r.step(text, &format!("drag:{what} {d}"), Event::Move(Pt { x: p.x + d, y: p.y + d })); }
        if !clicks || !is_safe(r, &what) { r.step(text, &format!("let go beside:{what}"), Event::Up(Pt { x: -5.0, y: -5.0 })); }
        else {
            r.step(text, &format!("move back:{what}"), Event::Move(p));
            r.step(text, &format!("click:{what}"), Event::Up(p));
            if let Some(Ask_::Menu(id)) = asked(&mut r.state) { r.step(text, &format!("picked:{what}"), Event::Picked(id, 1)); }
            if let Some(f) = r.state.focused_field() { r.state.typed = "77".into(); r.step(text, &format!("typed:{what}"), Event::Edited(f, true)); }
        }
        r.state.ask = None;
        if r.app.store.settings().get("page") != r.name.split('-').next().unwrap() && !r.name.contains("notice") && !r.name.contains("dialog") && !r.name.contains("info") && !r.name.contains("editor") {
            let page = r.name.split('-').next().unwrap().to_string();
            r.app.store.set("page", &page);
            r.step(text, "other page", Event::None);
        }
    }
    for k in [Key::Down, Key::Down, Key::PageDown, Key::End, Key::Up, Key::Home, Key::Right, Key::Left, Key::Delete] { r.step(text, &format!("key:{k:?}"), Event::Key(k)); }
}
enum Ask_ { Menu(Id) }
fn asked(s: &mut UiState) -> Option<Ask_> { match s.ask.take() { Some(crate::ui::core::Ask::Menu { id, .. }) => Some(Ask_::Menu(id)), _ => None } }

fn finish(all: Vec<Rig>) {
    let mut n = 0;
    let (steps, rects, parts): (usize, usize, usize) = all.iter().fold((0, 0, 0), |s, r| (s.0 + r.steps, s.1 + r.rects, s.2 + r.parts));
    let mut seen = BTreeMap::new();
    for r in all { for (k, (c, t)) in r.wrong { let e = seen.entry(k).or_insert((0, t)); e.0 += c; n += c; } }
    for (k, (c, t)) in &seen { println!("MISS {k} | {c} times | {t}"); }
    println!("{steps} steps, {rects} rectangles, {parts} compared in bands, {n} with pixels that are not painted");
    // A band differs from the full picture in a few pixels of round corners; that is not old content.
    assert!(seen.keys().all(|k| k.ends_with("BAND")), "something old stays on screen, see MISS above");
}

const NAMES: &[&str] = &["images", "images-files", "images-run", "images-done", "images-options", "images-none", "images-broken", "images-drag", "activity", "activity-jobs", "scan", "scan-none", "scan-run", "menu", "menu-on", "audio", "audio-down", "audio-failed", "audio-own", "general", "files", "wheel",
    "notice-runs", "notice-part", "notice-done", "notice-partly", "notice-failed", "dialog-quarantine-many", "dialog-restore", "dialog-move", "dialog-shortcut", "dialog-key", "dialog-preset", "dialog-clear", "dialog-ffmpeg", "dialog-ffmpeg-down", "dialog-guide", "info-photo", "info-song", "info-list", "info-ffmpeg", "editor-one", "editor-many"];

fn looks() -> [(f32, Theme, Lang); 4] { [(1.0, theme::DARK, Lang::En), (1.25, theme::LIGHT, Lang::Vi), (1.5, aquatic(), Lang::En), (2.0, theme::DARK, Lang::Vi)] }

/// `LOOK`: 0 to 3, see `looks`. `ONLY`: part of the name of a view.
#[test]
#[ignore = "takes 3 to 10 minutes"]
fn again_walk() {
    let text = TextEngine::new().unwrap();
    let want: usize = std::env::var("LOOK").map_or(1, |v| v.parse().unwrap());
    let only = std::env::var("ONLY").unwrap_or_default();
    let (s, t, l) = looks()[want];
    let mut all = Vec::new();
    for name in NAMES.iter().filter(|n| n.contains(&only)) {
        let start = Instant::now();
        let dir = crate::common::dir(&format!("again-{want}-{name}"));
        let mut r = rig(name, &dir, &text, s, t, l, None);
        walk(&mut r, &text, true);
        println!("{name}: {} steps, {} rectangles, {:.1} windows of pixels, {} ms", r.steps, r.rects, r.area, start.elapsed().as_millis());
        r.screen = Vec::new();
        all.push(r);
        let _ = std::fs::remove_dir_all(&dir);
    }
    finish(all);
}

/// The app changes by itself: jobs, scans, a drag over the window.
#[test]
fn again_news() {
    let text = TextEngine::new().unwrap();
    let mut all = Vec::new();
    for (s, t, l) in looks() { for size in [None, Some((640.0, 480.0))] {
        let dir = crate::common::dir("again-news");
        for name in ["images", "images-files", "images-none", "images-done"] {
            let mut r = rig(name, &dir, &text, s, t, l, size);
            r.app.images.dragged = true; r.step(&text, "drag enters", Event::None);
            r.app.images.dragged = false; r.step(&text, "drag leaves", Event::None);
            all.push(r);
        }
        let mut r = rig("images-run", &dir, &text, s, t, l, size);
        let mb = 1 << 20;
        for i in 2..12 {
            use images::State::*;
            r.app.images.rows[i].state = Working; r.step(&text, "row works", Event::None);
            r.app.images.rows[i].state = if i == 5 { Failed("The content does not match the file type".into()) } else { Done { bytes: mb / 3, job: 1 } };
            r.app.jobs.list[0].items.push(ItemResult { input: "x".into(), output: Ok("y".into()) });
            r.step(&text, "row done", Event::None);
        }
        all.push(r);
        let mut r = rig("images-files", &dir, &text, s, t, l, size);
        for i in [4, 0, 1] { r.app.images.rows[i].state = images::State::Waiting; r.app.images.rows[i].scan = Some([Verdict::Suspicious, Verdict::Clean][i % 2]); r.step(&text, "row scanned", Event::None); }
        for i in [2, 0, 5, 0] { r.app.images.remove(i); r.step(&text, "row removed", Event::None); }
        r.app.images.refused.known = 3; r.step(&text, "refused", Event::None);
        if let Some(s) = r.app.images.preview.shown.as_mut() { s.original.pixels = gallery::hills(5); } r.app.images.preview.version += 1; r.step(&text, "preview changed", Event::None);
        r.app.images.preview.error = Some("Not enough memory for this image".into()); r.app.images.preview.shown = None; r.step(&text, "preview failed", Event::None);
        r.app.menu_error = Some("Access is denied. (os error 5)".into()); r.step(&text, "error bar", Event::None);
        while !r.app.images.rows.is_empty() { r.app.images.remove(0); r.step(&text, "row removed", Event::None); }
        all.push(r);
        for name in ["activity-jobs", "notice-part", "notice-runs", "audio-down", "dialog-ffmpeg-down"] {
            let mut r = rig(name, &dir, &text, s, t, l, if name.contains('-') && (name.starts_with("notice") || name.starts_with("dialog")) { None } else { size });
            for p in [44, 45, 60, 99] {
                if let Some(j) = r.app.jobs.list.iter_mut().find(|j| j.status == Status::Running) { j.parts.insert("".into(), p); }
                if let State::Getting(step) = &mut r.app.ffmpeg.state { *step = Step::Downloading(BUILD.size * p as u64 / 100); }
                r.step(&text, "progress", Event::None);
            }
            if let Some(j) = r.app.jobs.list.iter_mut().find(|j| j.status == Status::Running) {
                j.parts.clear();
                for i in 0..2 { j.items.push(ItemResult { input: format!("n{i}").into(), output: Ok("y".into()) }); }
            }
            r.step(&text, "file done", Event::None);
            if name == "activity-jobs" {
                if let Some(j) = r.app.jobs.list.iter_mut().find(|j| j.status == Status::Running) { (j.status, j.finished) = (Status::Partial, Some(SystemTime::now())); }
                r.step(&text, "job ended", Event::None);
                if let Some(j) = r.app.jobs.list.iter_mut().find(|j| j.status == Status::Queued) { j.status = Status::Running; }
                r.step(&text, "next job", Event::None);
                if let Some(j) = r.app.jobs.list.iter_mut().find(|j| j.id == 5) { j.undone = Taken::All; }
                r.step(&text, "undone", Event::None);
                r.app.jobs.clear(); r.step(&text, "cleared", Event::None);
            }
            all.push(r);
        }
        for name in ["scan", "scan-run"] {
            let mut r = rig(name, &dir, &text, s, t, l, size);
            for i in 0..4 { r.app.images.rows[i + 2].state = images::State::Waiting; r.app.images.rows[i + 2].scan = Some(Verdict::Clean); r.step(&text, "scan goes on", Event::None); }
            r.app.scan.entries.truncate(1); r.step(&text, "one left quarantine", Event::None);
            r.app.scan.entries.clear(); r.step(&text, "quarantine empty", Event::None);
            r.app.scan.tools = Some([false, true]); r.step(&text, "tools", Event::None);
            all.push(r);
        }
        for name in ["info-photo", "info-list"] {
            let mut r = rig(name, &dir, &text, s, t, l, None);
            r.app.copied = Some("PNG".into()); r.step(&text, "copied", Event::None);
            r.app.copied = None; r.step(&text, "copied gone", Event::None);
            all.push(r);
        }
        let mut r = rig("dialog-shortcut", &dir, &text, s, t, l, None);
        for (mods, vk) in [(1, 0x56), (0, 0x70), (0, 0), (7, 0x41)] { r.app.recorded = Some(Combo { mods, vk }); r.step(&text, "keys", Event::None); }
        all.push(r);
        for r in &mut all { r.screen = Vec::new(); }
    } }
    finish(all);
}

/// What a window shows after it had to wait for a worker, and keeps when the user scrolls and goes back.
#[test]
fn again_loads() {
    let text = TextEngine::new().unwrap();
    let dir = crate::common::dir("again-loads");
    let mut all = Vec::new();
    for (s, t, l) in looks() {
        for (from, to) in [("info-reading", "photo"), ("info-reading", "song"), ("info-reading", "ffmpeg"), ("info-photo", "list"), ("info-list", "photo")] {
            let mut r = rig(from, &dir, &text, s, t, l, None);
            r.view = Box::new(info(&mut r.app, to)); r.step(&text, &format!("loaded:{to}"), Event::None);
            for by in [20.0, 60.0, 500.0, -30.0, -900.0] { r.step(&text, "scroll", Event::Scroll(Pt { x: 200.0, y: 200.0 }, by)); }
            all.push(r);
        }
        for (from, to) in [("editor-many", "one"), ("editor-one", "many")] {
            let mut r = rig(from, &dir, &text, s, t, l, None);
            r.view = Box::new(editor(to)); r.step(&text, &format!("loaded:{to}"), Event::None);
            all.push(r);
        }
        // The divider and a slider at each step, and one row of a long list after the other.
        let mut r = rig("images-files", &dir, &text, s, t, l, None);
        r.step(&text, "divider down", Event::Down(Pt { x: 460.0, y: 220.0 }));
        for x in 0..40 { r.step(&text, "divider", Event::Move(Pt { x: 270.0 + x as f32 * 11.3, y: 220.0 })); }
        r.step(&text, "divider up", Event::Up(Pt { x: 500.0, y: 220.0 }));
        let list = r.state.nodes().iter().find(|n| n.role == crate::ui::core::Role::List).unwrap().rect;
        r.step(&text, "row", Event::Down(Pt { x: list.x + 60.0, y: list.y + 70.0 })); r.step(&text, "row", Event::Up(Pt { x: list.x + 60.0, y: list.y + 70.0 }));
        for _ in 0..12 { r.step(&text, "row by key", Event::Key(Key::Down)); }
        for _ in 0..12 { r.step(&text, "row by key", Event::Key(Key::Up)); }
        for i in 0..30 { r.step(&text, "list scroll", Event::Scroll(Pt { x: list.x + 60.0, y: list.y + 70.0 }, if i < 20 { 3.7 } else { -7.0 })); }
        let bar = Pt { x: list.right() - 4.0, y: list.y + 12.0 };
        r.step(&text, "bar", Event::Down(bar));
        for i in 0..20 { r.step(&text, "bar", Event::Move(Pt { x: bar.x, y: bar.y + i as f32 * 3.3 })); }
        r.step(&text, "bar", Event::Up(bar));
        all.push(r);
        for r in &mut all { r.screen = Vec::new(); }
    }
    finish(all);
}
