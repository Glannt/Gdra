//! The two system-wide input hooks and the thread they run on. They only compare what happens with Gdra's keys and post a
//! `Signal` to the resident; nothing is stored or logged. Windows takes a slow hook away from everybody, so the
//! callbacks touch numbers only: no lock, no memory, no waiting.
//!
//! The mouse hook is there while the wheel is on, the keyboard hook while anything needs a key. Together they follow a
//! drag from Explorer by themselves, so nothing is sampled and no other thread is needed.
use super::{WM_INPUT, keys::{ALT, CTRL, Combo, SHIFT, Shortcut, WIN}};
use std::{sync::{atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU8, AtomicU32, Ordering::Relaxed}, mpsc}, thread::{Builder, JoinHandle}};
use windows::{Win32::{Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM}, System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::{GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY}, WindowsAndMessaging::*}}, core::{PCWSTR, w}};

/// What the hooks tell the resident; it travels in the two numbers of a `WM_INPUT`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Signal {
    Fired(Shortcut),
    /// Pressed while the shortcut dialog is in front; for the wheel key without modifiers.
    Recorded(Combo),
    /// The wheel key was pressed during a drag from Explorer, with the pointer here.
    Open { x: i32, y: i32 },
    /// The wheel key again: next ring.
    Cycle,
    /// Esc, or a click beside a wheel that waits for a click.
    Cancel,
    /// The button of a drag with an open wheel was released.
    DragEnded,
}

impl Signal {
    pub fn pack(self) -> (WPARAM, LPARAM) {
        let two = |a: u32, b: u32| (a as u64 | (b as u64) << 32) as isize;
        let (kind, value) = match self {
            Self::Fired(s) => (0, s as isize),
            Self::Recorded(c) => (1, two(c.mods, c.vk)),
            Self::Open { x, y } => (2, two(x as u32, y as u32)),
            Self::Cycle => (3, 0),
            Self::Cancel => (4, 0),
            Self::DragEnded => (5, 0),
        };
        (WPARAM(kind), LPARAM(value))
    }
    /// `None` for numbers that `pack` never makes: any program can post to our window.
    pub fn unpack(kind: WPARAM, value: LPARAM) -> Option<Self> {
        let (a, b) = (value.0 as u32, (value.0 as u64 >> 32) as u32);
        Some(match kind.0 {
            0 => Self::Fired(Shortcut::ALL.into_iter().find(|s| *s as isize == value.0)?),
            1 if a < 16 && (1..=0xFE).contains(&b) => Self::Recorded(Combo { mods: a, vk: b }),
            2 => Self::Open { x: a as i32, y: b as i32 },
            3 => Self::Cycle,
            4 => Self::Cancel,
            5 => Self::DragEnded,
            _ => return None,
        })
    }
}

// ---- what an event means

const ESC: u32 = 0x1B;
/// No keyboard has this key. See `mask_modifier_release`.
const MASK: u32 = 0xE8;
/// Pixels to move before a press is a drag (SM_CXDRAG).
const DRAG: i32 = 4;

/// Of the left button since it went down on Explorer.
const NONE: u8 = 0;
const DOWN: u8 = 1;
const DRAGGING: u8 = 2;
const OPENED: u8 = 3;

/// What the shortcut dialog wants to hear when it is in front.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Record { No, Shortcut, /** One key, for the wheel. */ Key }

/// Written by the main thread and by the hooks, read by the hooks.
struct Watch {
    /// `modifiers << 16 | key`; 0 = off.
    combos: [AtomicU32; 4],
    trigger: AtomicU32,
    wheel: AtomicBool,
    /// A wheel that waits for a click is open.
    click: AtomicBool,
    trigger_down: AtomicBool,
    /// The wheel key went down after the button but before the pointer moved, and is still held.
    early: AtomicBool,
    /// A key whose press was swallowed: its repeats and its release are, too.
    held: AtomicU32,
    drag: AtomicU8,
    from: (AtomicI32, AtomicI32),
    at: (AtomicI32, AtomicI32),
}

#[derive(Clone, Copy)]
struct Press { vk: u32, down: bool, /** Made by a program. */ injected: bool, mods: u32, recording: Record }

#[derive(Clone, Copy)]
enum Mouse { Down { on_explorer: bool, on_wheel: bool }, Up, Move }

#[derive(Default, Clone, Copy, PartialEq, Debug)]
struct Answer { swallow: bool, signal: Option<Signal>, /** See `mask_modifier_release`. */ mask: bool }

/// The left and right key as one, so that a shortcut works with both.
fn generic(vk: u32) -> u32 { match vk { 0xA0 | 0xA1 => 0x10, 0xA2 | 0xA3 => 0x11, 0xA4 | 0xA5 => 0x12, 0x5C => 0x5B, v => v } }
fn is_modifier(vk: u32) -> bool { matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B) }
/// Tab, Enter, Space and the arrows move about in the shortcut dialog while no modifier makes them a shortcut.
fn moves_in_dialog(vk: u32) -> bool { matches!(vk, 0x09 | 0x0D | 0x20 | 0x25..=0x28) }

impl Watch {
    const fn new() -> Self {
        const fn point() -> (AtomicI32, AtomicI32) { (AtomicI32::new(0), AtomicI32::new(0)) }
        Self { combos: [const { AtomicU32::new(0) }; 4], trigger: AtomicU32::new(0), wheel: AtomicBool::new(false), click: AtomicBool::new(false),
            trigger_down: AtomicBool::new(false), early: AtomicBool::new(false), held: AtomicU32::new(0), drag: AtomicU8::new(NONE), from: point(), at: point() }
    }

    fn set(&self, want: &Want) {
        for (to, c) in self.combos.iter().zip(want.combos) { to.store(if c.vk == 0 { 0 } else { c.mods << 16 | c.vk }, Relaxed); }
        self.trigger.store(want.trigger, Relaxed);
        self.wheel.store(want.wheel, Relaxed);
        if !want.wheel { self.drag.store(NONE, Relaxed); }
    }

    fn key(&self, p: Press) -> Answer {
        let is_trigger = p.vk == self.trigger.load(Relaxed);
        // Windows repeats a key that is held down.
        let first = is_trigger && self.trigger_down.swap(p.down, Relaxed) != p.down && p.down;
        if first || is_trigger && !p.down { self.early.store(first && self.drag.load(Relaxed) == DOWN, Relaxed); }
        let swallow = |signal| { self.held.store(p.vk, Relaxed); Answer { swallow: true, signal, mask: false } };
        if !p.down {
            let ours = self.held.compare_exchange(p.vk, 0, Relaxed, Relaxed).is_ok();
            return Answer { swallow: ours, ..Answer::default() };
        }
        let (drag, click) = (self.drag.load(Relaxed), self.click.load(Relaxed));
        match p.vk {
            // During a drag it must reach Explorer too, which then ends the drag.
            ESC if drag == OPENED => return Answer { signal: Some(Signal::Cancel), ..Answer::default() },
            ESC if click => return swallow(Some(Signal::Cancel)),
            ESC => return Answer::default(),
            _ => {}
        }
        if first && drag == DRAGGING {
            self.drag.store(OPENED, Relaxed);
            return Answer { signal: Some(Signal::Open { x: self.at.0.load(Relaxed), y: self.at.1.load(Relaxed) }), ..Answer::default() };
        }
        if first && drag == OPENED { return Answer { signal: Some(Signal::Cycle), ..Answer::default() }; }
        if is_trigger && click && p.recording == Record::No {
            let signal = first.then_some(Signal::Cycle);
            // A letter would select a file in Explorer; a modifier alone does nothing there, and swallowing one confuses programs.
            return if is_modifier(p.vk) { Answer { signal, ..Answer::default() } } else { swallow(signal) };
        }
        // Win opens Start, so it cannot be the wheel key.
        if p.recording == Record::Key && !p.injected && p.vk != 0x5B && !moves_in_dialog(p.vk) {
            let signal = Some(Signal::Recorded(Combo { mods: 0, vk: p.vk }));
            return if is_modifier(p.vk) { Answer { signal, ..Answer::default() } } else { swallow(signal) };
        }
        if p.injected || is_modifier(p.vk) { return Answer::default(); }
        if p.recording == Record::Shortcut {
            if p.mods & (ALT | CTRL | WIN) == 0 && moves_in_dialog(p.vk) { return Answer::default(); }
            return Answer { mask: true, ..swallow(Some(Signal::Recorded(Combo { mods: p.mods, vk: p.vk }))) };
        }
        let hit = self.combos.iter().zip(Shortcut::ALL).find(|(c, s)| c.load(Relaxed) == (p.mods << 16 | p.vk) && (*s != Shortcut::Wheel || self.wheel.load(Relaxed)));
        let Some((_, which)) = hit else { return Answer::default() };
        let repeat = self.held.load(Relaxed) == p.vk;
        Answer { mask: !repeat, ..swallow((!repeat).then_some(Signal::Fired(which))) }
    }

    fn mouse(&self, m: Mouse, x: i32, y: i32) -> Option<Signal> {
        match m {
            Mouse::Down { on_explorer, on_wheel } => {
                let before = self.drag.swap(if on_explorer && self.wheel.load(Relaxed) { DOWN } else { NONE }, Relaxed);
                for p in [&self.from, &self.at] { p.0.store(x, Relaxed); p.1.store(y, Relaxed); }
                self.early.store(false, Relaxed);
                // Another button breaks a drag off.
                if before == OPENED { return Some(Signal::DragEnded); }
                (self.click.load(Relaxed) && !on_wheel).then_some(Signal::Cancel)
            }
            Mouse::Move => {
                let drag = self.drag.load(Relaxed);
                if drag == NONE { return None; }
                self.at.0.store(x, Relaxed);
                self.at.1.store(y, Relaxed);
                let far = (x - self.from.0.load(Relaxed)).abs() > DRAG || (y - self.from.1.load(Relaxed)).abs() > DRAG;
                if drag != DOWN || !far { return None; }
                let open = self.early.swap(false, Relaxed);
                self.drag.store(if open { OPENED } else { DRAGGING }, Relaxed);
                open.then_some(Signal::Open { x, y })
            }
            Mouse::Up => (self.drag.swap(NONE, Relaxed) == OPENED).then_some(Signal::DragEnded),
        }
    }
}

// ---- the callbacks

static WATCH: Watch = Watch::new();
/// The window that gets the signals.
static TARGET: AtomicIsize = AtomicIsize::new(0);
/// The shortcut dialog; 0 = closed. Keys are recorded only while it is in front, or no other program could be typed in.
static DIALOG: AtomicIsize = AtomicIsize::new(0);
/// The dialog wants a single key: `Record::Key`.
static ONE_KEY: AtomicBool = AtomicBool::new(false);
/// Hooks that should be there: see `MOUSE` and `KEYS`.
static HOOKS: AtomicU8 = AtomicU8::new(0);
const MOUSE: u8 = 1;
const KEYS: u8 = 2;

fn tell(s: Signal) {
    let (w, l) = s.pack();
    // SAFETY: posting two numbers.
    unsafe { let _ = PostMessageW(Some(HWND(TARGET.load(Relaxed) as _)), WM_INPUT, w, l); }
}

fn is_down(vk: i32) -> bool {
    // SAFETY: takes a number, gives a number.
    unsafe { GetAsyncKeyState(vk) < 0 }
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: this is what `l` points to for this code.
        let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
        if k.vkCode != MASK {
            let mods = [(0x12, ALT), (0x11, CTRL), (0x10, SHIFT), (0x5B, WIN), (0x5C, WIN)].iter().fold(0, |all, (vk, bit)| if is_down(*vk) { all | bit } else { all });
            let dialog = DIALOG.load(Relaxed);
            // SAFETY: asks for a handle.
            let recording = if dialog == 0 || unsafe { GetForegroundWindow() }.0 as isize != dialog { Record::No } else if ONE_KEY.load(Relaxed) { Record::Key } else { Record::Shortcut };
            let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let a = WATCH.key(Press { vk: generic(k.vkCode), down, injected: k.flags.contains(LLKHF_INJECTED), mods, recording });
            if let Some(s) = a.signal { tell(s); }
            if a.mask { mask_modifier_release(mods); }
            if a.swallow { return LRESULT(1); }
        }
    }
    // SAFETY: the values Windows gave.
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// As PowerToys does it: Windows saw Win or Alt go down but not the key we swallowed, so letting go would open Start or
/// the menu bar. A key that does not exist in between prevents that. The only place in Gdra that sends input.
fn mask_modifier_release(mods: u32) {
    if mods & (ALT | WIN) == 0 { return; }
    let key = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(MASK as u16), dwFlags: flags, ..Default::default() } } };
    // SAFETY: the size is that of the elements.
    unsafe { SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32); }
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: this is what `l` points to for this code.
        let p = unsafe { &*(l.0 as *const MSLLHOOKSTRUCT) }.pt;
        let what = match w.0 as u32 {
            WM_MOUSEMOVE => Some(Mouse::Move),
            WM_LBUTTONDOWN => { let (on_explorer, on_wheel) = under(p); Some(Mouse::Down { on_explorer, on_wheel }) }
            // Ends a waiting wheel like a click beside it, but starts no drag.
            WM_RBUTTONDOWN => Some(Mouse::Down { on_explorer: false, on_wheel: under(p).1 }),
            WM_LBUTTONUP => Some(Mouse::Up),
            _ => None,
        };
        if let Some(s) = what.and_then(|m| WATCH.mouse(m, p.x, p.y)) { tell(s); }
    }
    // SAFETY: the values Windows gave.
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// Class of the wheel's window.
pub const WHEEL_CLASS: PCWSTR = w!("Gdra.Wheel");

/// Whether the window at `p` is one of Explorer or the desktop, and whether it is the wheel.
fn under(p: POINT) -> (bool, bool) {
    // SAFETY: asks about windows.
    unsafe {
        let class = Class::of(GetAncestor(WindowFromPoint(p), GA_ROOT));
        (class.is_folder() || class.is_desktop(), class.is(WHEEL_CLASS))
    }
}

/// Name of a window class, kept on the stack.
pub struct Class([u16; 32], usize);
impl Class {
    pub fn of(window: HWND) -> Self {
        let mut name = [0; 32];
        // SAFETY: Windows writes no further than the buffer.
        let n = unsafe { GetClassNameW(window, &mut name) };
        Self(name, n.max(0) as usize)
    }
    fn is(&self, name: PCWSTR) -> bool {
        // SAFETY: all callers give constants from `w!`, which end with 0.
        self.0[..self.1] == *unsafe { name.as_wide() }
    }
    /// An Explorer window.
    pub fn is_folder(&self) -> bool { self.is(w!("CabinetWClass")) || self.is(w!("ExploreWClass")) }
    pub fn is_desktop(&self) -> bool { self.is(w!("Progman")) || self.is(w!("WorkerW")) }
}

// ---- the thread

/// What the hooks are for at the moment.
pub struct Want { pub combos: [Combo; 4], /** Virtual-key code of the wheel key. */ pub trigger: u32, pub wheel: bool, /** The shortcut dialog and what it records. */ pub dialog: Option<(HWND, Record)> }

impl Want {
    fn hooks(&self) -> u8 {
        let keys = self.wheel || self.dialog.is_some() || self.combos.iter().zip(Shortcut::ALL).any(|(c, s)| c.vk != 0 && s != Shortcut::Wheel);
        (if self.wheel { MOUSE } else { 0 }) | if keys { KEYS } else { 0 }
    }
}

/// The thread with the hooks, while there are any.
#[derive(Default)]
pub struct Hooks(Option<(u32, JoinHandle<()>)>);

const SYNC: u32 = WM_APP;

impl Hooks {
    /// Never call this in a test or an isolated run: a hook sees all input of whoever is at the PC.
    pub fn set(&mut self, target: HWND, want: &Want) {
        WATCH.set(want);
        TARGET.store(target.0 as isize, Relaxed);
        ONE_KEY.store(want.dialog.is_some_and(|d| d.1 == Record::Key), Relaxed);
        DIALOG.store(want.dialog.map_or(0, |d| d.0.0 as isize), Relaxed);
        HOOKS.store(want.hooks(), Relaxed);
        if want.hooks() == 0 { return self.stop(); }
        if self.0.is_none() { self.0 = start(); }
        // SAFETY: posting a number.
        if let Some((id, _)) = &self.0 { unsafe { let _ = PostThreadMessageW(*id, SYNC, WPARAM(0), LPARAM(0)); } }
    }

    pub fn stop(&mut self) {
        let Some((id, thread)) = self.0.take() else { return };
        // SAFETY: posting a number.
        unsafe { let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)); }
        let _ = thread.join();
    }
}

/// While a wheel waits for a click, Esc, the wheel key and clicks beside it are for the wheel.
pub fn wait_for_click(on: bool) { WATCH.click.store(on, Relaxed); }

fn start() -> Option<(u32, JoinHandle<()>)> {
    let (tx, rx) = mpsc::sync_channel(1);
    let thread = Builder::new().name("input".into()).stack_size(64 << 10).spawn(move || {
        let mut m = MSG::default();
        // SAFETY: the message loop of this thread; the hooks are removed before it ends.
        unsafe {
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE); // from here on messages can be posted
            let _ = tx.send(GetCurrentThreadId());
            let exe = GetModuleHandleW(None).ok().map(Into::into);
            let mut set: [Option<HHOOK>; 2] = [None; 2];
            loop {
                let more = GetMessageW(&mut m, None, 0, 0).0 > 0;
                if m.message != SYNC && more { continue; }
                let want = if more { HOOKS.load(Relaxed) } else { 0 };
                for (hook, bit) in set.iter_mut().zip([MOUSE, KEYS]) {
                    match (*hook, want & bit != 0) {
                        (None, true) => *hook = if bit == MOUSE { SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), exe, 0) } else { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), exe, 0) }.ok(),
                        (Some(h), false) => { let _ = UnhookWindowsHookEx(h); *hook = None; }
                        _ => {}
                    }
                }
                if !more { return; }
            }
        }
    }).ok()?;
    Some((rx.recv().ok()?, thread))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win::keys;

    const SHIFT_KEY: u32 = 0x10;
    const Q: u32 = 0x51;
    fn want(hotkeys: &str, trigger: u32, wheel: bool) -> Want { Want { combos: keys::parse(hotkeys), trigger, wheel, dialog: None } }
    fn watch(trigger: u32) -> Watch { let w = Watch::new(); w.set(&want("3:32;3:86;0:0;8:71", trigger, true)); w }
    fn press(vk: u32, mods: u32) -> Press { Press { vk, down: true, injected: false, mods, recording: Record::No } }
    fn release(vk: u32) -> Press { Press { down: false, ..press(vk, 0) } }
    const PASS: Answer = Answer { swallow: false, signal: None, mask: false };
    const SWALLOW: Answer = Answer { swallow: true, ..PASS };
    fn says(signal: Signal) -> Answer { Answer { signal: Some(signal), ..PASS } }
    const DOWN_ON_EXPLORER: Mouse = Mouse::Down { on_explorer: true, on_wheel: false };

    #[test]
    fn a_shortcut_fires_once_and_other_keys_pass() {
        let w = watch(SHIFT_KEY);
        assert_eq!(w.key(press(0x20, 3)), Answer { swallow: true, signal: Some(Signal::Fired(Shortcut::Wheel)), mask: true });
        assert_eq!(w.key(press(0x20, 3)), SWALLOW, "repeated by Windows");
        assert_eq!((w.key(release(0x20)), w.key(release(0x20))), (SWALLOW, PASS));
        for p in [press(0x20, 0), press(0x20, 2), press(0x20, 7), press(ESC, 3), press(0x11, 2), Press { injected: true, ..press(0x20, 3) }] { assert_eq!(w.key(p), PASS); }
        assert_eq!(w.key(press(0x47, 8)).signal, Some(Signal::Fired(Shortcut::Open)), "Win+G is ours before the Game Bar sees it");
        w.set(&want("3:32;3:86;0:0;0:0", SHIFT_KEY, false));
        assert_eq!(w.key(press(0x20, 3)), PASS, "the wheel is off");
        assert_eq!(w.key(press(0x56, 3)).signal, Some(Signal::Fired(Shortcut::Clipboard)), "the others still work");
    }

    #[test]
    fn the_wheel_opens_only_during_a_drag_from_explorer() {
        let w = watch(SHIFT_KEY);
        let tap = || { let a = w.key(press(SHIFT_KEY, 4)); assert_eq!(w.key(press(SHIFT_KEY, 4)), PASS, "held"); assert_eq!(w.key(release(SHIFT_KEY)), PASS); a };
        assert_eq!(tap(), PASS);
        w.mouse(DOWN_ON_EXPLORER, 100, 100);
        w.mouse(Mouse::Move, 104, 96);
        assert_eq!(tap(), PASS, "pressed, not dragged yet");
        w.mouse(Mouse::Move, 105, 100);
        w.mouse(Mouse::Move, -300, 40);
        assert_eq!((tap(), tap()), (says(Signal::Open { x: -300, y: 40 }), says(Signal::Cycle)));
        assert_eq!(w.key(press(ESC, 0)), says(Signal::Cancel), "and Explorer gets it as well");
        assert_eq!((w.mouse(Mouse::Up, 0, 0), w.mouse(Mouse::Up, 0, 0)), (Some(Signal::DragEnded), None));
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        w.mouse(Mouse::Move, 50, 50);
        tap();
        assert_eq!(w.mouse(Mouse::Down { on_explorer: false, on_wheel: true }, 0, 0), Some(Signal::DragEnded), "the right button breaks it off");
        // Pressed just before the pointer moves, and still held: it opens as soon as there is a drag, once.
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        assert_eq!((w.key(press(SHIFT_KEY, 4)), w.key(press(SHIFT_KEY, 4))), (PASS, PASS));
        assert_eq!([w.mouse(Mouse::Move, 3, 0), w.mouse(Mouse::Move, 9, 2), w.mouse(Mouse::Move, 20, 2)], [None, Some(Signal::Open { x: 9, y: 2 }), None]);
        assert_eq!((w.key(release(SHIFT_KEY)), tap()), (PASS, says(Signal::Cycle)));
        assert_eq!(w.mouse(Mouse::Up, 0, 0), Some(Signal::DragEnded));
        // In another program, and with the key held from before.
        w.mouse(Mouse::Down { on_explorer: false, on_wheel: false }, 0, 0);
        w.mouse(Mouse::Move, 50, 50);
        assert_eq!(tap(), PASS);
        w.key(press(SHIFT_KEY, 4));
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        w.mouse(Mouse::Move, 50, 50);
        assert_eq!(w.key(press(SHIFT_KEY, 4)), PASS, "Shift was down before the drag");
        assert_eq!(w.mouse(Mouse::Up, 0, 0), None);
    }

    #[test]
    fn a_waiting_wheel_gets_its_keys_without_the_focus() {
        let w = watch(Q);
        assert_eq!(w.key(press(Q, 0)), PASS);
        w.key(release(Q));
        w.click.store(true, Relaxed);
        assert_eq!((w.key(press(Q, 0)), w.key(press(Q, 0)), w.key(release(Q))), (Answer { swallow: true, ..says(Signal::Cycle) }, SWALLOW, SWALLOW), "Explorer would jump to a file with Q");
        assert_eq!((w.key(press(ESC, 0)), w.key(release(ESC))), (Answer { swallow: true, ..says(Signal::Cancel) }, SWALLOW));
        assert_eq!(w.mouse(Mouse::Down { on_explorer: true, on_wheel: false }, 0, 0), Some(Signal::Cancel));
        assert_eq!(w.mouse(Mouse::Down { on_explorer: false, on_wheel: true }, 0, 0), None);
        let w = watch(SHIFT_KEY);
        w.click.store(true, Relaxed);
        assert_eq!((w.key(press(SHIFT_KEY, 4)), w.key(release(SHIFT_KEY))), (says(Signal::Cycle), PASS), "a modifier is never swallowed");
    }

    #[test]
    fn the_dialog_records_shortcuts_and_can_be_used_with_the_keyboard() {
        let w = watch(SHIFT_KEY);
        let press = |vk, mods| w.key(Press { recording: Record::Shortcut, ..press(vk, mods) });
        for combo in [Combo { mods: 3, vk: 0x20 }, Combo { mods: WIN, vk: 0x45 }, Combo { mods: SHIFT, vk: 0x41 }, Combo { mods: CTRL, vk: 0x09 }] {
            assert_eq!(press(combo.vk, combo.mods), Answer { swallow: true, signal: Some(Signal::Recorded(combo)), mask: true });
            assert_eq!(w.key(release(combo.vk)), SWALLOW);
        }
        for (vk, mods) in [(ESC, 0), (0x09, 0), (0x09, 4), (0x0D, 0), (0x20, 0), (0x11, 2), (SHIFT_KEY, 4)] { assert_eq!(press(vk, mods), PASS, "{vk:#x}"); }
    }

    #[test]
    fn the_wheel_key_can_be_a_modifier() {
        let w = watch(SHIFT_KEY);
        let press = |vk| w.key(Press { recording: Record::Key, ..press(vk, 0) });
        let recorded = |vk| says(Signal::Recorded(Combo { mods: 0, vk }));
        for vk in [SHIFT_KEY, 0x11, 0x12] { assert_eq!((press(vk), w.key(release(vk))), (recorded(vk), PASS), "programs must see a modifier"); }
        assert_eq!((press(Q), w.key(release(Q))), (Answer { swallow: true, ..recorded(Q) }, SWALLOW));
        for vk in [ESC, 0x09, 0x0D, 0x20, 0x26, 0x5B] { assert_eq!(press(vk), PASS, "{vk:#x}"); }
    }

    #[test]
    fn hooks_are_there_only_while_something_needs_them() {
        let hooks = |keys: &str, wheel| want(keys, SHIFT_KEY, wheel).hooks();
        assert_eq!((hooks("0:0;0:0;0:0;0:0", true), hooks("0:0;3:86;0:0;0:0", false)), (MOUSE | KEYS, KEYS));
        assert_eq!(hooks("3:32;0:0;0:0;0:0", false), 0, "the shortcut of a wheel that is off");
        assert_eq!(Want { dialog: Some((HWND::default(), Record::Shortcut)), ..want("", SHIFT_KEY, false) }.hooks(), KEYS);
    }

    #[test]
    fn signals_read_back() {
        let combo = Combo { mods: 15, vk: 0xFE };
        for s in Shortcut::ALL.map(Signal::Fired).into_iter().chain([Signal::Recorded(combo), Signal::Open { x: -1920, y: 2000 }, Signal::Cycle, Signal::Cancel, Signal::DragEnded]) {
            let (w, l) = s.pack();
            assert_eq!(Signal::unpack(w, l), Some(s));
        }
        for (w, l) in [(0, 4), (0, -1), (1, 0), (1, -1), (6, 0), (usize::MAX, 0)] { assert_eq!(Signal::unpack(WPARAM(w), LPARAM(l)), None); }
    }

    /// The work of one event, with everything the callbacks ask Windows except the posting. No hook is set.
    #[test]
    fn an_event_takes_far_less_than_a_millisecond() {
        let w = watch(SHIFT_KEY);
        let mut times: Vec<u128> = (0..30_000).map(|i| {
            let t = std::time::Instant::now();
            match i % 3 {
                0 => { w.mouse(Mouse::Move, i, i); }
                1 => { let (on_explorer, on_wheel) = under(POINT { x: i % 1000, y: 10 }); w.mouse(Mouse::Down { on_explorer, on_wheel }, i, i); }
                _ => { let mods = [0x10, 0x11, 0x12, 0x5B, 0x5C].iter().filter(|k| is_down(**k)).count() as u32; w.key(press(0x41 + i as u32 % 20, mods & 4)); }
            }
            t.elapsed().as_nanos()
        }).collect();
        times.sort_unstable();
        let (mean, p99) = (times.iter().sum::<u128>() / times.len() as u128, times[times.len() * 99 / 100]);
        println!("per event: {mean} ns on average, p99 {p99} ns, most {} ns", times[times.len() - 1]);
        assert!(p99 < 1_000_000, "p99 {p99} ns");
    }

    /// Shift between the button and the first move: every order that a hand can make.
    #[test]
    fn an_early_wheel_key_opens_one_wheel_and_only_for_a_drag_of_the_left_button() {
        const RIGHT: Mouse = Mouse::Down { on_explorer: false, on_wheel: false };
        let far = |w: &Watch| w.mouse(Mouse::Move, 60, 60);
        let shift = |w: &Watch| w.key(press(SHIFT_KEY, 4));
        // Released before the pointer moved: no wheel, the next press opens it.
        let w = watch(SHIFT_KEY);
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        shift(&w); w.key(release(SHIFT_KEY));
        assert_eq!(far(&w), None);
        assert_eq!(shift(&w), says(Signal::Open { x: 60, y: 60 }));
        w.key(release(SHIFT_KEY)); w.mouse(Mouse::Up, 0, 0);
        // Pressed twice before the move.
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        shift(&w); w.key(release(SHIFT_KEY)); shift(&w);
        assert_eq!([far(&w), far(&w)], [Some(Signal::Open { x: 60, y: 60 }), None]);
        assert_eq!(shift(&w), PASS, "still held: it does not turn");
        assert_eq!(w.mouse(Mouse::Up, 0, 0), Some(Signal::DragEnded));
        w.key(release(SHIFT_KEY));
        // A click without a drag, Shift still held into the next drag: that is a selection.
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        shift(&w);
        assert_eq!(w.mouse(Mouse::Up, 0, 0), None);
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        assert_eq!(far(&w), None, "held from before the button");
        w.mouse(Mouse::Up, 0, 0); w.key(release(SHIFT_KEY));
        // The right button comes in between, or is the only one.
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        shift(&w); w.mouse(RIGHT, 0, 0);
        assert_eq!(far(&w), None);
        w.key(release(SHIFT_KEY)); w.mouse(Mouse::Up, 0, 0);
        w.mouse(RIGHT, 0, 0); shift(&w);
        assert_eq!(far(&w), None);
        w.key(release(SHIFT_KEY));
        // Down elsewhere.
        w.mouse(Mouse::Down { on_explorer: false, on_wheel: false }, 0, 0); shift(&w);
        assert_eq!(far(&w), None);
        w.key(release(SHIFT_KEY)); w.mouse(Mouse::Up, 0, 0);
        // Esc closes it, and the key opens no other one in the same drag.
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        shift(&w); assert!(far(&w).is_some());
        assert_eq!(w.key(press(ESC, 0)), says(Signal::Cancel));
        w.key(release(SHIFT_KEY));
        assert_eq!(shift(&w), says(Signal::Cycle), "nothing is open to turn");
        w.key(release(SHIFT_KEY)); w.mouse(Mouse::Up, 0, 0);
        // The wheel is switched off while the key is held.
        w.mouse(DOWN_ON_EXPLORER, 0, 0); shift(&w);
        w.set(&want("0:0;0:0;0:0;0:0", SHIFT_KEY, false));
        assert_eq!(far(&w), None);
        // A letter as the wheel key goes on to Explorer during a drag.
        let w = watch(Q);
        w.mouse(DOWN_ON_EXPLORER, 0, 0);
        assert_eq!(w.key(press(Q, 0)), PASS);
        assert_eq!(far(&w), Some(Signal::Open { x: 60, y: 60 }));
    }
}
