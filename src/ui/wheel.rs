//! What the wheel shows and what a pointer, a key or time does to it. No window and no drawing, so all of it is tested;
//! every function gets the time from its caller.
use super::{canvas::Pt, i18n::Lang, season::Season};
use crate::{app::App, domain::{context::FileContext, modules, registry::{self, Descriptor, Mode, Op, Text}}, win::keys};
use std::{f32::consts::TAU, time::{Duration, Instant}};

pub const HUB: f32 = 62.0;
pub const RIM: f32 = 176.0;
/// How much the item under the pointer grows.
pub const GROW: f32 = 6.0;
const OPENING: Duration = Duration::from_millis(180);
const SWITCHING: Duration = Duration::from_millis(240);
/// After the button was released: a drop on the wheel comes within this time.
const DROP_WAIT: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit { Center, Item(usize), Outside }

/// Which part of a wheel with `n` items is at `v` from its middle. The first item is at the top, then clockwise.
fn hit(v: Pt, n: usize) -> Hit {
    let r = v.x.hypot(v.y);
    if r < HUB { return Hit::Center; }
    if r > RIM + 2.0 * GROW || n == 0 { return Hit::Outside; }
    let step = TAU / n as f32;
    let a = (v.x.atan2(-v.y) + step / 2.0).rem_euclid(TAU);
    Hit::Item(((a / step) as usize).min(n - 1))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry { Leaf(Descriptor), Group(Text, Vec<Descriptor>) }

impl Entry {
    pub fn label(&self) -> Text { match self { Self::Leaf(d) => d.label, Self::Group(name, _) => *name } }
    pub fn is_group(&self) -> bool { matches!(self, Self::Group(..)) }
    pub fn icon(&self) -> char {
        match self { Self::Leaf(d) => icon(d.op), Self::Group(_, v) => match v[0].op { Op::Convert(_) => '\u{E712}', op => icon(op) } }
    }
}

fn icon(op: Op) -> char {
    match op {
        Op::Convert(_) => '\u{EB9F}',
        Op::Audio(_) => '\u{E8D6}',
        Op::Rotate(_) => '\u{E7AD}',
        Op::Flip(_) => '\u{E8AB}',
        Op::Grayscale => '\u{E793}',
        Op::Compress(_) => '\u{E73F}',
        Op::StripMetadata => '\u{E8EC}',
        Op::Edit(_) => '\u{E70F}',
        Op::Reveal => '\u{ED25}',
        Op::CopyPath | Op::CopyName => '\u{E8C8}',
        Op::Terminal => '\u{E756}',
        Op::CopyTo => '\u{E8DA}',
        Op::MoveTo => '\u{E8DE}',
        Op::Zip => '\u{E7B8}',
        Op::Extract => '\u{E8B7}',
        Op::Info => '\u{E946}',
    }
}

/// `ops` as one ring: a group takes the place of its first member, and one that has a single member is just that member.
fn fold(ops: impl Iterator<Item = Descriptor>) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for d in ops {
        let Some(name) = d.group else { out.push(Entry::Leaf(d)); continue };
        match out.iter_mut().find_map(|e| match e { Entry::Group(g, v) if *g == name => Some(v), _ => None }) {
            Some(v) => v.push(d),
            None => out.push(Entry::Group(name, vec![d])),
        }
    }
    out.into_iter().map(|e| match e { Entry::Group(_, v) if v.len() == 1 => Entry::Leaf(v[0]), e => e }).collect()
}

/// What the settings say about the wheel.
#[derive(Clone)]
pub struct Config {
    /// Those the user wants to see, in the user's order.
    ops: Vec<Descriptor>,
    dwell: Duration,
    pub motion: bool,
    pub season: Option<Season>,
    /// Name of the key that turns to the next ring.
    pub key: String,
}

impl Config {
    pub fn of(app: &App, season: Option<Season>) -> Self {
        let s = app.store.settings();
        Self { ops: chosen(modules::ops(|m| s.module_on(m.id)), s.get("wheel_hidden"), s.get("wheel_order")), dwell: Duration::from_millis(s.int("dwell_ms") as u64),
            motion: !s.flag("wheel_motion_off"), season, key: keys::name(s.int("trigger")) }
    }

    /// All operations and the settings of the first launch, for pictures and tests.
    #[cfg(debug_assertions)]
    pub fn plain(season: Option<Season>) -> Self { Self { ops: registry::all().collect(), dwell: Duration::from_secs(1), motion: true, season, key: "Shift".into() } }
}

/// `hidden` and `order` are lists of ids with commas. What the user never moved comes after, as in the registry.
fn chosen(ops: impl Iterator<Item = Descriptor>, hidden: &str, order: &str) -> Vec<Descriptor> {
    ordered(ops.filter(|d| !hidden.split(',').any(|h| h == d.id)), order)
}

pub fn ordered(ops: impl Iterator<Item = Descriptor>, order: &str) -> Vec<Descriptor> {
    let mut ops: Vec<Descriptor> = ops.collect();
    ops.sort_by_key(|d| order.split(',').position(|o| o == d.id).unwrap_or(usize::MAX));
    ops
}

/// How a new ring comes in: the next mode turns into its place, a group rises out of the hub.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Switch { Turn, Rise }

#[derive(Debug, PartialEq)]
pub enum Outcome { Stay, Close, Run(Descriptor) }

pub struct Wheel {
    /// Opened during a drag: holding opens groups and a drop runs. Otherwise clicks do both.
    pub drag: bool,
    pub mode: Mode,
    /// `None` until the drag has told what it carries.
    pub files: Option<FileContext>,
    pub config: Config,
    pub ring: Vec<Entry>,
    /// The open group.
    pub group: Option<Text>,
    pub hover: Hit,
    /// Where the pointer is, from the middle.
    at: Option<Pt>,
    hovered: Instant,
    released: Option<Instant>,
    pub opened: Instant,
    switched: Instant,
    pub switch: Switch,
}

impl Wheel {
    pub fn new(config: Config, mode: Mode, drag: bool, files: Option<FileContext>, now: Instant) -> Self {
        let mut w = Self { drag, mode, files, config, ring: Vec::new(), group: None, hover: Hit::Outside, at: None, hovered: now, released: None, opened: now,
            switched: now.checked_sub(SWITCHING).unwrap_or(now), switch: Switch::Turn };
        if !w.has(mode) { w.mode = w.next(); }
        w.fill(now);
        w
    }

    /// Before the files are known everything is offered; the drop is checked again.
    fn offered(&self, mode: Mode) -> impl Iterator<Item = Descriptor> { self.config.ops.iter().filter(move |d| d.mode == mode && self.files.as_ref().is_none_or(|f| registry::can_apply(d, f).is_ok())).copied() }
    fn has(&self, mode: Mode) -> bool { self.offered(mode).next().is_some() }
    /// The rings that have something for these files.
    pub fn modes(&self) -> Vec<Mode> { [Mode::Convert, Mode::Tools, Mode::Actions].into_iter().filter(|m| self.has(*m)).collect() }
    /// The ring after this one, without those that would be empty; this one when there is no other.
    fn next(&self) -> Mode { [self.mode.next(), self.mode.next().next()].into_iter().find(|m| self.has(*m)).unwrap_or(self.mode) }

    fn fill(&mut self, now: Instant) {
        let was = self.lit().map(Entry::label);
        self.ring = fold(self.offered(self.mode));
        let inside = self.ring.iter().find_map(|e| match e { Entry::Group(g, v) if Some(*g) == self.group => Some(v.clone()), _ => None });
        match inside { Some(v) => self.ring = v.into_iter().map(Entry::Leaf).collect(), None => self.group = None }
        self.hover = self.under();
        // Another item came under the pointer: it is held from now.
        if self.lit().map(Entry::label) != was { self.hovered = now; }
    }

    fn show(&mut self, mode: Mode, group: Option<Text>, how: Switch, now: Instant) {
        (self.mode, self.group, self.switch, self.switched) = (mode, group, how, now);
        self.fill(now);
    }

    pub fn cycle(&mut self, now: Instant) { self.turn(self.next(), now); }
    fn turn(&mut self, to: Mode, now: Instant) { if to != self.mode || self.group.is_some() { self.show(to, None, Switch::Turn, now); } }
    pub fn set_files(&mut self, files: FileContext, now: Instant) {
        self.files = Some(files);
        if self.has(self.mode) { self.fill(now); } else { self.show(self.next(), None, Switch::Turn, now); }
    }

    /// What the pointer is on. It may rest while the ring changes.
    fn under(&self) -> Hit { self.at.map_or(Hit::Outside, |v| hit(v, self.ring.len())) }

    /// `at`: from the middle of the wheel; `None` when the pointer left it. True when it looks different now.
    pub fn point(&mut self, at: Option<Pt>, now: Instant) -> bool {
        self.at = at;
        let h = self.under();
        let new = h != self.hover;
        if new { (self.hover, self.hovered) = (h, now); }
        new
    }

    fn lit(&self) -> Option<&Entry> { match self.hover { Hit::Item(i) => self.ring.get(i), _ => None } }
    /// The operation under the pointer.
    pub fn leaf(&self) -> Option<Descriptor> { match self.lit() { Some(Entry::Leaf(d)) => Some(*d), _ => None } }

    /// Opens the group under the pointer, or leaves the open one when the pointer is on the hub.
    fn enter(&mut self, now: Instant) -> bool {
        let to = match (self.hover, self.lit()) {
            (_, Some(Entry::Group(g, _))) => Some(*g),
            (Hit::Center, _) if self.group.is_some() => None,
            _ => return false,
        };
        self.show(self.mode, to, Switch::Rise, now);
        true
    }

    pub fn click(&mut self, now: Instant) -> Outcome {
        if self.enter(now) { return Outcome::Stay; }
        match self.leaf() { Some(d) => Outcome::Run(d), None => Outcome::Close }
    }

    /// The files were dropped here.
    pub fn dropped(&self) -> Outcome { self.leaf().map_or(Outcome::Close, Outcome::Run) }
    /// The button of the drag is up. When the files were dropped elsewhere, nobody tells the wheel.
    pub fn drag_ended(&mut self, now: Instant) { self.released.get_or_insert(now); }

    /// Does what is due.
    pub fn tick(&mut self, now: Instant) -> Outcome {
        if self.released.is_some_and(|t| now >= t + DROP_WAIT) { return Outcome::Close; }
        if self.holds() && now >= self.hovered + self.config.dwell { self.enter(now); }
        Outcome::Stay
    }

    /// Holding here opens or leaves a group.
    fn holds(&self) -> bool {
        self.drag && match self.hover { Hit::Item(i) => self.ring.get(i).is_some_and(Entry::is_group), Hit::Center => self.group.is_some(), Hit::Outside => false }
    }

    /// How long nothing changes by itself; `None` = until something happens.
    pub fn sleep(&self, now: Instant) -> Option<Duration> {
        let moves = self.config.motion && (now < self.opened + OPENING || now < self.switched + SWITCHING);
        let frame = if moves { Some(Duration::from_millis(16)) } else if self.config.motion && self.config.season.is_some() { Some(Duration::from_millis(33)) } else { None };
        let until = |t: Instant| t.saturating_duration_since(now);
        [frame, self.released.map(|t| until(t + DROP_WAIT)), self.holds().then(|| until(self.hovered + self.config.dwell))].into_iter().flatten().min()
    }

    /// How far the opening and the change of the ring are, 0 to 1, slower at the end.
    pub fn progress(&self, now: Instant) -> (f32, f32) {
        let part = |since: Instant, all: Duration| {
            let t = (now.saturating_duration_since(since).as_secs_f32() / all.as_secs_f32()).min(1.0);
            if self.config.motion { 1.0 - (1.0 - t).powi(3) } else { 1.0 }
        };
        (part(self.opened, OPENING), part(self.switched, SWITCHING))
    }

    /// Title and second line of the hub; the line is empty when there is nothing to say.
    pub fn hub(&self, lang: Lang) -> (&'static str, String) {
        let title = lang.pick(self.group.unwrap_or(self.mode.label()));
        let line = match (&self.files, self.group.is_some()) {
            (_, true) if self.drag => lang.tr("Hold to go back", "Giữ để quay lại").into(),
            (_, true) => lang.tr("Click to go back", "Bấm để quay lại").into(),
            (None, _) if self.next() == self.mode => String::new(),
            (None, _) => format!("{}: {}", self.config.key, lang.pick(self.next().label())),
            (Some(f), _) => match f.items.len() {
                0 => lang.tr("No files", "Chưa có tệp").into(),
                1 => lang.tr("1 file", "1 tệp").into(),
                n => format!("{n} {}", lang.tr("files", "tệp")),
            },
        };
        (title, line)
    }

    /// Why the ring is empty.
    pub fn empty(&self, lang: Lang) -> &'static str {
        if self.files.as_ref().is_some_and(FileContext::is_empty) { lang.tr("Select or copy files in Explorer first", "Hãy chọn hoặc sao chép tệp trong Explorer trước") }
        else { lang.tr("No action fits all these files", "Không có thao tác nào hợp với tất cả tệp này") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::context::{FileKind, Item};

    fn ms(n: u64) -> Duration { Duration::from_millis(n) }

    fn files(names: &[&str]) -> FileContext {
        FileContext { items: names.iter().map(|n| Item { path: n.into(), name: n.to_string(), kind: if n.ends_with("txt") { FileKind::Other } else { FileKind::Image } }).collect() }
    }
    fn wheel(drag: bool, files: Option<FileContext>) -> (Wheel, Instant) { let now = Instant::now(); (Wheel::new(Config::plain(None), Mode::Convert, drag, files, now), now) }
    fn labels(w: &Wheel) -> Vec<&str> { w.ring.iter().map(|e| e.label().0).collect() }
    /// Puts the pointer on the middle of item `i`, or on the hub.
    fn on(w: &mut Wheel, i: Option<usize>, now: Instant) {
        let (a, r) = (i.unwrap_or(0) as f32 * TAU / w.ring.len() as f32, if i.is_some() { 120.0 } else { 0.0 });
        w.point(Some(Pt { x: a.sin() * r, y: -a.cos() * r }), now);
    }
    fn index(w: &Wheel, label: &str) -> usize { labels(w).iter().position(|l| *l == label).unwrap() }

    #[test]
    fn every_place_belongs_to_one_item() {
        let at = |x, y, n| hit(Pt { x, y }, n);
        assert_eq!([at(0.0, 0.0, 6), at(0.0, -100.0, 6), at(100.0, 0.0, 4), at(-100.0, 0.0, 4), at(0.0, 189.0, 4), at(100.0, 0.0, 0)],
            [Hit::Center, Hit::Item(0), Hit::Item(1), Hit::Item(3), Hit::Outside, Hit::Outside]);
        assert_eq!(at(0.0, -187.0, 4), Hit::Item(0), "a little outside still counts, because the item grows");
        for k in 0..360 { let a = (k as f32).to_radians(); assert!(matches!(at(a.sin() * 120.0, -a.cos() * 120.0, 7), Hit::Item(i) if i < 7)); }
    }

    #[test]
    fn rings_have_groups_and_follow_the_settings() {
        let (mut w, now) = wheel(true, None);
        assert_eq!(labels(&w), ["PNG", "JPG", "WebP", "AVIF", "More", "MP3", "WAV"]);
        w.cycle(now);
        assert_eq!(labels(&w), ["Rotate", "Flip", "Edit…", "Grayscale", "Remove metadata", "Compress"]);
        w.cycle(now);
        assert_eq!((labels(&w).len(), w.mode), (8, Mode::Actions));
        w.cycle(now);
        assert_eq!(w.mode, Mode::Convert);

        let tools = |hidden: &str, order: &str| fold(chosen(registry::all(), hidden, order).into_iter().filter(|d| d.mode == Mode::Tools)).iter().map(|e| e.label().0).collect::<Vec<_>>();
        assert_eq!(tools("tool.image.flip.v,tool.image.edit", "tool.image.grayscale,gone,tool.image.flip.h"), ["Grayscale", "Horizontal", "Rotate", "Remove metadata", "Compress"], "a group of one is that one");
    }

    #[test]
    fn only_what_fits_all_files_is_offered() {
        let (mut w, now) = wheel(true, None);
        w.set_files(files(&["a.png", "b.png"]), now);
        assert_eq!((labels(&w), w.modes()), (vec!["JPG", "WebP", "AVIF", "More"], vec![Mode::Convert, Mode::Tools, Mode::Actions]));
        let (w, _) = wheel(false, Some(files(&[])));
        assert_eq!((labels(&w), w.empty(Lang::En), w.modes()), (vec![], "Select or copy files in Explorer first", vec![]));
    }

    /// Nobody should turn past rings that have nothing for these files.
    #[test]
    fn rings_without_an_action_for_the_files_are_skipped() {
        let actions = ["Copy as text", "Copy to…", "Move to…", "Compress to ZIP"];
        let (mut w, now) = wheel(true, None);
        w.set_files(files(&["a.png", "b.txt"]), now + ms(500));
        assert_eq!((labels(&w), w.mode, w.modes()), (actions.to_vec(), Mode::Actions, vec![Mode::Actions]));
        assert_eq!(w.sleep(now + ms(501)), Some(ms(16)), "the ring turns into its place");
        w.cycle(now + ms(5000));
        assert_eq!((w.mode, w.sleep(now + ms(5001))), (Mode::Actions, None), "there is no other ring");
        assert_eq!(wheel(false, Some(files(&["b.txt"]))).0.mode, Mode::Actions, "also when the files are known from the start");

        // The user hid all tools.
        let (mut w, now) = wheel(true, None);
        w.config.ops.retain(|d| d.mode != Mode::Tools);
        assert_eq!(w.hub(Lang::En).1, "Shift: Actions");
        w.cycle(now);
        assert_eq!(w.mode, Mode::Actions);
        w.set_files(files(&["a.png"]), now);
        assert_eq!(w.mode, Mode::Actions, "a ring that the user chose stays while it has something");
        w.cycle(now);
        assert_eq!(w.mode, Mode::Convert);
    }

    #[test]
    fn a_click_opens_a_group_at_once_and_runs_an_item() {
        let (mut w, now) = wheel(false, Some(files(&["a.png"])));
        let more = index(&w, "More");
        on(&mut w, Some(more), now);
        assert_eq!((w.click(now), w.group, labels(&w)), (Outcome::Stay, Some(("More", "Khác")), vec!["BMP", "TIFF", "GIF", "ICO", "TGA", "QOI"]));
        on(&mut w, None, now);
        assert_eq!((w.click(now), w.group), (Outcome::Stay, None), "back");
        on(&mut w, Some(0), now);
        assert!(matches!(w.click(now), Outcome::Run(d) if d.id == "convert.image.jpg"));
        on(&mut w, None, now);
        assert_eq!(w.click(now), Outcome::Close);
        w.point(None, now);
        assert_eq!(w.click(now), Outcome::Close);
        assert_eq!(w.sleep(now + ms(500)), None, "holding does nothing here");
    }

    #[test]
    fn holding_opens_a_group_during_a_drag_and_a_drop_runs() {
        let (mut w, now) = wheel(true, Some(files(&["a.png"])));
        let more = index(&w, "More");
        on(&mut w, Some(more), now + ms(300));
        assert_eq!((w.dropped(), w.sleep(now + ms(300))), (Outcome::Close, Some(ms(1000))), "a group is not an action");
        on(&mut w, Some(more), now + ms(900));
        w.tick(now + ms(1299));
        assert_eq!(w.group, None);
        w.tick(now + ms(1300));
        assert_eq!((w.group.is_some(), w.leaf().is_some(), w.switch), (true, true, Switch::Rise), "an item of the group is under the pointer now");
        on(&mut w, Some(0), now + ms(1400));
        w.tick(now + ms(5000));
        assert!(matches!(w.dropped(), Outcome::Run(d) if d.id == "convert.image.bmp"));
        on(&mut w, None, now + ms(5000));
        w.tick(now + ms(6000));
        assert_eq!(w.group, None, "held on the hub");
    }

    #[test]
    fn it_goes_soon_after_a_drop_elsewhere() {
        let (mut w, now) = wheel(true, None);
        assert_eq!(w.tick(now + ms(60_000)), Outcome::Stay);
        w.drag_ended(now + ms(60_000));
        assert_eq!((w.sleep(now + ms(60_100)), w.tick(now + ms(60_299)), w.tick(now + ms(60_300))), (Some(ms(200)), Outcome::Stay, Outcome::Close));
    }

    #[test]
    fn the_timer_runs_only_while_something_moves() {
        let (mut w, now) = wheel(false, Some(files(&["a.png"])));
        assert_eq!((w.sleep(now), w.sleep(now + ms(180))), (Some(ms(16)), None));
        w.cycle(now + ms(500));
        assert_eq!((w.sleep(now + ms(739)), w.sleep(now + ms(740))), (Some(ms(16)), None));
        w.config.season = Some(Season::Winter);
        assert_eq!(w.sleep(now + ms(900)), Some(ms(33)));
        w.config.motion = false;
        assert_eq!((w.sleep(now), w.progress(now)), (None, (1.0, 1.0)));
    }

    #[test]
    fn the_hub_says_what_is_picked_and_what_to_do() {
        let line = |w: &Wheel, l| w.hub(l).1;
        let (mut w, now) = wheel(true, None);
        assert_eq!((w.hub(Lang::En), w.hub(Lang::Vi)), (("Convert", "Shift: Tools".into()), ("Chuyển đổi", "Shift: Công cụ".into())));
        for (names, en, vi) in [(&["a.png"][..], "1 file", "1 tệp"), (&["a.png", "b.png"], "2 files", "2 tệp"), (&[], "No files", "Chưa có tệp")] {
            w.set_files(files(names), now);
            assert_eq!((line(&w, Lang::En), line(&w, Lang::Vi)), (en.into(), vi.into()));
        }
        w.set_files(files(&["a.png"]), now);
        let more = index(&w, "More");
        on(&mut w, Some(more), now);
        w.enter(now);
        assert_eq!(w.hub(Lang::En), ("More", "Hold to go back".into()));
        w.drag = false;
        assert_eq!(line(&w, Lang::Vi), "Bấm để quay lại");
    }

    fn kinds(all: &[(&str, FileKind)]) -> FileContext { FileContext { items: all.iter().map(|(n, k)| Item { path: n.into(), name: n.to_string(), kind: *k }).collect() } }

    /// The kinds of files that people drag, before and after they are known, from every ring.
    #[test]
    fn every_kind_of_file_lands_in_a_ring_that_has_something() {
        use FileKind::*;
        use Mode::*;
        let cases: [(&str, FileContext, &[Mode]); 11] = [
            ("txt", kinds(&[("a.txt", Other)]), &[Actions]),
            ("mp4", kinds(&[("a.mp4", Video)]), &[Actions]),
            ("wav", kinds(&[("a.wav", Audio)]), &[Convert, Actions]),
            ("mp3", kinds(&[("a.mp3", Audio)]), &[Convert, Actions]),
            ("image", kinds(&[("a.png", Image)]), &[Convert, Tools, Actions]),
            ("zip", kinds(&[("a.zip", Archive)]), &[Actions]),
            ("folder", kinds(&[("a", Folder)]), &[Actions]),
            ("image and mp4", kinds(&[("a.png", Image), ("a.mp4", Video)]), &[Actions]),
            ("image and wav", kinds(&[("a.png", Image), ("a.wav", Audio)]), &[Actions]),
            ("two sounds", kinds(&[("a.mp3", Audio), ("a.wav", Audio)]), &[Convert, Actions]),
            ("wav and folder", kinds(&[("a.wav", Audio), ("b", Folder)]), &[Actions]),
        ];
        for (name, files, want) in &cases {
            for start in 0..3 {
                let (mut w, now) = wheel(true, None);
                for i in 0..start { w.cycle(now + ms(i)); }
                let was = w.mode;
                w.set_files(files.clone(), now + ms(900));
                assert_eq!(w.modes(), *want, "{name}");
                assert!(!w.ring.is_empty() && w.has(w.mode), "{name} from {was:?}");
                if want.contains(&was) { assert_eq!(w.mode, was, "{name}: the ring of the user stays"); }
                // Turning visits each of them once and comes back.
                let mut seen = vec![w.mode];
                for i in 0..want.len() as u64 { w.cycle(now + ms(2000 + i)); assert!(!w.ring.is_empty(), "{name}"); seen.push(w.mode); }
                assert_eq!(seen.first(), seen.last(), "{name}");
                seen.pop();
                seen.sort_by_key(|m| *m as u8);
                assert_eq!(seen, *want, "{name}");
            }
            // Known from the start, as with the shortcut.
            let (w, _) = wheel(false, Some(files.clone()));
            assert_eq!(w.mode, want[0], "{name}");
        }
    }

    #[test]
    fn hidden_actions_and_modules_that_are_off_leave_no_empty_ring() {
        let now = Instant::now();
        let with = |off: &[&str], hidden: &str, files: Option<FileContext>| {
            let mut c = Config::plain(None);
            c.ops = chosen(modules::ops(|m| !off.contains(&m.id)), hidden, "");
            Wheel::new(c, Mode::Convert, true, files, now)
        };
        // Audio off: a sound has only actions.
        let mut w = with(&["audio"], "", None);
        w.set_files(kinds(&[("a.wav", FileKind::Audio)]), now);
        assert_eq!((w.mode, w.modes()), (Mode::Actions, vec![Mode::Actions]));
        // Files off: a text file has nothing at all, and the wheel says so.
        let mut w = with(&["files"], "", None);
        assert_eq!(w.modes(), [Mode::Convert, Mode::Tools]);
        w.set_files(kinds(&[("a.txt", FileKind::Other)]), now);
        assert_eq!((w.modes(), w.ring.len(), w.empty(Lang::En)), (vec![], 0, "No action fits all these files"));
        w.cycle(now + ms(1));
        assert_eq!((w.ring.len(), w.click(now + ms(2))), (0, Outcome::Close));
        // WAV hidden: an MP3 has nothing to become.
        let mut w = with(&[], "convert.audio.wav", None);
        w.set_files(kinds(&[("a.mp3", FileKind::Audio)]), now);
        assert_eq!(w.mode, Mode::Actions);
        // Everything of Convert and Tools off, before the files are known.
        let mut w = with(&["images", "audio"], "", None);
        assert_eq!((w.mode, w.modes()), (Mode::Actions, vec![Mode::Actions]));
        assert_eq!(w.hub(Lang::En), ("Actions", String::new()), "the key turns to no other ring");
        w.cycle(now);
        assert_eq!(w.mode, Mode::Actions);
        // Nothing at all.
        let w = with(&["images", "audio", "files"], "", None);
        assert!(w.ring.is_empty() && w.modes().is_empty());
    }

    /// The files are known while a group is open and the pointer rests.
    #[test]
    fn a_group_that_is_open_when_the_files_come_in() {
        let open = || {
            let (mut w, now) = wheel(true, None);
            let more = index(&w, "More");
            on(&mut w, Some(more), now);
            w.tick(now + ms(1000));
            assert!(w.group.is_some());
            on(&mut w, Some(4), now + ms(1100));
            (w, now)
        };
        // It fits: the group stays, and what is in it.
        let (mut w, now) = open();
        w.set_files(kinds(&[("a.png", FileKind::Image)]), now + ms(1200));
        assert_eq!((w.group.is_some(), labels(&w).len(), w.leaf().unwrap().label.0), (true, 6, "TGA"));
        // A sound: the group is gone, its ring is Convert.
        let (mut w, now) = open();
        w.set_files(kinds(&[("a.wav", FileKind::Audio)]), now + ms(1200));
        assert_eq!((w.group, w.mode, labels(&w)), (None, Mode::Convert, vec!["MP3"]));
        // A video: another ring, no group.
        let (mut w, now) = open();
        w.set_files(kinds(&[("a.mp4", FileKind::Video)]), now + ms(1200));
        assert_eq!((w.group, w.mode), (None, Mode::Actions));
        assert!(lit_is_under(&w) && w.leaf().is_some());
        assert_eq!(w.dropped(), Outcome::Run(w.leaf().unwrap()));
    }

    /// The lit item is the one at the place of the pointer.
    fn lit_is_under(w: &Wheel) -> bool { w.hover == w.at.map_or(Hit::Outside, |v| hit(v, w.ring.len())) }

    #[test]
    fn a_resting_pointer_lights_what_comes_under_it() {
        // On WebP, then the drag turns out to carry a PNG: the ring is shorter.
        let (mut w, now) = wheel(true, None);
        let webp = index(&w, "WebP");
        on(&mut w, Some(webp), now);
        let place = w.at;
        w.set_files(files(&["a.png"]), now + ms(500));
        let lit = w.leaf();
        assert!(lit_is_under(&w) && lit.is_some());
        assert!(!w.point(place, now + ms(600)), "a move of nothing changes nothing");
        assert_eq!((w.leaf(), w.dropped()), (lit, Outcome::Run(lit.unwrap())), "the drop runs what was lit");

        // For every place, every ring and a turn of the ring.
        for k in 0..36 {
            let a = k as f32 * TAU / 36.0;
            for names in [&["a.png"][..], &["a.txt"], &["a.png", "b.txt"], &[]] {
                let (mut w, now) = wheel(true, None);
                w.point(Some(Pt { x: a.sin() * 120.0, y: -a.cos() * 120.0 }), now);
                w.set_files(files(names), now + ms(100));
                assert!(lit_is_under(&w), "{names:?} at {k}");
                w.cycle(now + ms(200));
                assert!(lit_is_under(&w), "{names:?} at {k}, turned");
            }
        }

        // A pointer that is not there lights nothing.
        let (mut w, now) = wheel(true, None);
        on(&mut w, Some(0), now);
        w.point(None, now);
        w.set_files(files(&["a.png"]), now);
        assert_eq!((w.hover, w.dropped()), (Hit::Outside, Outcome::Close));
    }

    /// A group that comes under a resting pointer has to be held as long as any other.
    #[test]
    fn a_group_that_comes_under_the_pointer_is_held_from_then() {
        let (mut w, now) = wheel(true, None);
        w.point(Some(Pt { x: -100.0, y: 0.0 }), now);
        assert!(w.leaf().is_some_and(|d| d.label.0 == "WAV" || d.label.0 == "MP3"));
        w.set_files(files(&["a.png"]), now + ms(5000));
        assert_eq!((w.hover, w.leaf()), (Hit::Item(index(&w, "More")), None));
        assert_eq!(w.sleep(now + ms(5000)), Some(ms(1000)));
        w.tick(now + ms(5999));
        assert_eq!(w.group, None);
        w.tick(now + ms(6000));
        assert!(w.group.is_some() && lit_is_under(&w));

        // One that was there all the time is not held anew.
        let (mut w, now) = wheel(true, Some(files(&["a.png"])));
        let more = index(&w, "More");
        on(&mut w, Some(more), now);
        w.set_files(files(&["a.png"]), now + ms(900));
        w.tick(now + ms(1000));
        assert!(w.group.is_some());
    }
}
