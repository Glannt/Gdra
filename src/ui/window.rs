//! Windows on screen: turns their messages into events for a view, repaints what changed, and does what a pass asked for
//! (menu, text box, tooltip). All state of the program lives here in one cell, which is never borrowed while a call into
//! Windows can come back as a message.
use super::{access, canvas::{self, Color, Pt, Rect}, core::{Ask, Env, Event, Id, Key, Ui, UiState}, edit_box, i18n::Lang, text::TextEngine, theme::Theme};
use crate::{app::App, domain::settings::Window as Saved, win::{drop::{self, Accept, Events}, menu, shell, system::{self, Monitor}}};
use std::{cell::RefCell, rc::Rc, time::{Duration, Instant}};
use windows::{Win32::{Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{Dwm::{DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute}, Gdi::{BeginPaint, ClientToScreen, EndPaint, HDC, InvalidateRect, PAINTSTRUCT, ScreenToClient}},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::{MARGINS, SetWindowTheme, TOOLTIPS_CLASSW, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_DELTOOLW, TTS_NOPREFIX, TTTOOLINFOW, WM_MOUSELEAVE},
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
        Input::KeyboardAndMouse::{EnableWindow, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP},
        WindowsAndMessaging::*},
}, core::{HSTRING, PCWSTR, PWSTR, w}};

/// What a window shows. It gets the same calls to draw and to answer events.
pub trait View {
    fn title(&self, lang: Lang) -> String;
    fn ui(&mut self, ui: &mut Ui, app: &mut App);
    /// `at`: where the window was.
    fn closed(&mut self, _app: &mut App, _at: Saved) {}
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Main,
    /// A question. Its width is that of the inside, its height that of the content; the main window waits for it.
    Dialog,
    /// Bottom right on the primary monitor, never with the focus, gone after `life`. Its size is as that of a dialog.
    Notice { life: Option<Duration> },
    /// Looks like a dialog, but belongs to no window and holds none up.
    Prompt,
    /// A window for one file. It opens beside the pointer, and opened again it shows the other file. Its sizes are those
    /// of its inside.
    Tool { resizable: bool },
}

pub struct Spec {
    /// There is one window with this key; opening it again brings it to the front, or shows the new notice or file in it.
    pub key: &'static str,
    pub kind: Kind,
    /// Outer size in DIPs, except for a tool.
    pub size: (f32, f32),
    pub min: (f32, f32),
    pub saved: Option<Saved>,
}

/// How windows look at the moment.
struct Look { theme: Theme, lang: Lang, mica: bool }

struct Win {
    hwnd: HWND,
    key: &'static str,
    kind: Kind,
    /// When a notice goes; `Err`: what is left of its time while the pointer is on it.
    ends: Option<Result<Instant, Duration>>,
    min: (f32, f32),
    view: Box<dyn View>,
    state: UiState,
    scale: f32,
    /// Windows draws the background (Mica, for a notice Acrylic); false also when it refused to.
    mica: bool,
    /// Windows will tell when the pointer leaves.
    tracked: bool,
    access: accesskit_windows::Adapter,
    edit: Option<(HWND, Id)>,
    tip: Option<HWND>,
    /// The node the tooltip is for.
    tipped: Option<Id>,
    accept: Option<Accept>,
}

struct Host {
    app: App,
    look: Look,
    /// Only while a window is open: it holds dwrite.dll and its fonts.
    text: Option<Rc<TextEngine>>,
    windows: Vec<Win>,
    /// Never in front and without the focus (measuring and tests beside a working user). As a tool window, because
    /// FancyZones moves normal new windows to the monitor in use.
    quiet: bool,
}

thread_local! { static HOST: RefCell<Option<Host>> = const { RefCell::new(None) }; }

/// `None` before `start`, and for a message that came while the state was in use (then Windows' default is right).
fn host<R>(f: impl FnOnce(&mut Host) -> R) -> Option<R> { HOST.with(|h| h.try_borrow_mut().ok()?.as_mut().map(f)) }
fn on<R>(hwnd: HWND, f: impl FnOnce(&mut Win) -> R) -> Option<R> { host(|h| h.windows.iter_mut().find(|w| w.hwnd == hwnd).map(f))? }

// ---- for the resident

pub fn start(app: App, quiet: bool) {
    let look = Look { theme: Theme::of("light"), lang: Lang::En, mica: false };
    HOST.with(|h| *h.borrow_mut() = Some(Host { app, look, text: None, windows: Vec::new(), quiet }));
    refresh();
}

/// Uses the state. `f` must not call anything that sends a message to a window.
pub fn app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> { host(|h| f(&mut h.app)) }
pub fn lang() -> Lang { host(|h| h.look.lang).unwrap_or(Lang::En) }

/// For the wheel, which draws by itself.
pub fn look() -> Option<(Rc<TextEngine>, Theme, Lang)> {
    host(|h| Some((match &h.text { Some(t) => t.clone(), None => TextEngine::new().ok()?.into() }, h.look.theme, h.look.lang))).flatten()
}
/// The open window with this key.
pub fn find(key: &str) -> Option<HWND> { host(|h| h.windows.iter().find(|w| w.key == key).map(|w| w.hwnd)).flatten() }

/// Open and not minimized.
pub fn is_shown(key: &str) -> bool {
    // SAFETY: asks about a window of this thread.
    find(key).is_some_and(|w| !unsafe { IsIconic(w) }.as_bool())
}

pub fn enable(key: &str) {
    // SAFETY: plain call for a window of this thread.
    if let Some(w) = find(key) { unsafe { let _ = EnableWindow(w, true); } }
}

/// Reads the look from the settings and Windows again and gives it to every window.
pub fn refresh() {
    let windows = host(|h| {
        let s = h.app.store.settings();
        let theme = Theme::of(s.get("theme_mode"));
        // With GDRA_MICA a debug build draws on the backdrop even where Windows shows it as a plain colour, to check the text.
        let forced = cfg!(debug_assertions) && std::env::var_os("GDRA_MICA").is_some();
        h.app.windows.transparency = (system::transparency_is_on() || forced) && !theme.high_contrast;
        h.look = Look { theme, lang: Lang::of(s.get("lang")), mica: s.flag("transparency") && h.app.windows.transparency };
        menu::set_dark(theme.is_dark());
        h.windows.iter().map(|w| w.hwnd).collect::<Vec<_>>()
    });
    for w in windows.into_iter().flatten() {
        dress(w);
        update(w);
    }
}

/// Lets every window show what changed in the app.
pub fn update_all() {
    for w in host(|h| h.windows.iter().map(|w| w.hwnd).collect::<Vec<_>>()).into_iter().flatten() { event(w, Event::None); }
}

/// Closes all, which saves where they were.
pub fn close_all() {
    while let Some(w) = host(|h| h.windows.last().map(|w| w.hwnd)).flatten() { close(w); }
}

/// Shows the window, or brings it to the front when it is open.
pub fn open(spec: Spec, view: Box<dyn View>) -> windows::core::Result<()> {
    const CLASS: PCWSTR = w!("Gdra.Window");
    let quiet = host(|h| h.quiet).unwrap_or(false);
    // SAFETY: plain window calls on the thread that owns all windows; nothing is borrowed while they run.
    unsafe {
        let notice = matches!(spec.kind, Kind::Notice { .. });
        if let Some(w) = find(spec.key) {
            if notice || matches!(spec.kind, Kind::Tool { .. }) {
                end_edit(w, edit_box::DROP);
                on(w, |win| (win.kind, win.view, win.state) = (spec.kind, view, UiState::default()));
                update(w);
            }
            if notice { live(w); } else if !quiet {
                if IsIconic(w).as_bool() { let _ = ShowWindow(w, SW_RESTORE); }
                let _ = SetForegroundWindow(w);
            }
            return Ok(());
        }
        let exe = GetModuleHandleW(None)?;
        let class = WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(procedure), hInstance: exe.into(), hIcon: LoadIconW(Some(exe.into()), PCWSTR(1 as _)).unwrap_or_default(), hCursor: LoadCursorW(None, IDC_ARROW)?, lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class); // fails when it is there already
        let title = HSTRING::from(view.title(lang()));
        // A question about a question belongs to that one.
        let above = host(|h| h.windows.iter().rfind(|w| w.kind == Kind::Dialog).map(|w| w.hwnd)).flatten();
        let owner = if spec.kind == Kind::Dialog { above.or_else(|| find("main")) } else { None };
        let (more, style) = match spec.kind {
            Kind::Main => (WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW),
            Kind::Dialog | Kind::Prompt => (WS_EX_DLGMODALFRAME, WS_POPUP | WS_CAPTION | WS_SYSMENU),
            Kind::Notice { .. } => (WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, WS_POPUP),
            Kind::Tool { resizable: true } => (WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW),
            Kind::Tool { resizable: false } => (WINDOW_EX_STYLE(0), WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX),
        };
        let monitors = system::monitors();
        let (at, min) = match (spec.kind, monitors.iter().find(|m| holds(m, shell::pointer())).or(monitors.first())) {
            (Kind::Tool { .. }, Some(m)) => {
                let mut frame = RECT::default();
                let _ = AdjustWindowRectExForDpi(&mut frame, style, false, more, (m.scale * 96.0).round() as u32);
                let (fw, fh) = (width(frame), height(frame));
                let size = ((spec.size.0 * m.scale).round() as i32 + fw, (spec.size.1 * m.scale).round() as i32 + fh);
                (beside(shell::pointer(), size, m), (spec.min.0 + fw as f32 / m.scale, spec.min.1 + fh as f32 / m.scale))
            }
            _ => (place(spec.saved, spec.size, spec.min, &monitors), spec.min),
        };
        let quiet = quiet || notice;
        let hwnd = CreateWindowExW(if quiet { more | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW } else { more }, CLASS, &title, style, at.left, at.top, at.right - at.left, at.bottom - at.top, owner, None, Some(exe.into()), None)?;
        let made = host(|h| {
            if h.text.is_none() { h.text = Some(TextEngine::new()?.into()); }
            let access = accesskit_windows::Adapter::new(hwnd, false, access::Sender::new(hwnd));
            h.windows.push(Win { hwnd, key: spec.key, kind: spec.kind, ends: None, min, view, state: UiState::default(), scale: scale_of(hwnd), mica: false, tracked: false, access, edit: None, tip: None, tipped: None, accept: None });
            Ok(())
        });
        if let Some(Err(e)) = made { let _ = DestroyWindow(hwnd); return Err(e); }
        dress(hwnd);
        event(hwnd, Event::None);
        if spec.kind == Kind::Main { let accept = drop::accept(hwnd, DRAG); on(hwnd, |w| w.accept = accept); }
        if let Some(o) = owner { let _ = EnableWindow(o, false); }
        live(hwnd);
        let _ = ShowWindow(hwnd, if quiet { SW_SHOWNOACTIVATE } else if spec.saved.is_some_and(|s| s.maximized) { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        if !quiet { let _ = SetForegroundWindow(hwnd); }
        // Not before: showing the window would end the typing.
        if let Some(id) = on(hwnd, |w| w.state.focused_field()).flatten() { event(hwnd, Event::Press(id)); }
        Ok(())
    }
}

/// Files dragged over the main window are for the Images page, whatever page it shows.
const DRAG: Events = Events {
    enter: |files| { app(|a| a.drag_images(!files.is_empty())); update_all(); },
    over: |_| app(|a| a.images.dragged) == Some(true),
    leave: || { app(|a| a.drag_images(false)); update_all(); },
    dropped: |files| { app(|a| a.drop_images(files)); update_all(); },
};

// ---- dialogs and notices

const LIFE: usize = 1;

/// Starts the time a notice has.
fn live(hwnd: HWND) {
    let time = on(hwnd, |w| {
        let Kind::Notice { life } = w.kind else { return None };
        w.ends = life.map(|l| Ok(Instant::now() + l));
        Some(life)
    }).flatten();
    if let Some(t) = time { set_timer(hwnd, t); }
}

/// The clock of a notice stands still while the pointer is on it.
fn hold(hwnd: HWND, still: bool) {
    let left = on(hwnd, |w| {
        let (end, left) = match w.ends? {
            Ok(at) if still => (Err(at.saturating_duration_since(Instant::now())), None),
            Err(left) if !still => (Ok(Instant::now() + left), Some(left)),
            _ => return None,
        };
        w.ends = Some(end);
        Some(left)
    }).flatten();
    if let Some(left) = left { set_timer(hwnd, left); }
}

fn set_timer(hwnd: HWND, after: Option<Duration>) {
    // SAFETY: a timer of our own window.
    unsafe { match after { Some(t) => { SetTimer(Some(hwnd), LIFE, t.as_millis() as u32, None); } None => { let _ = KillTimer(Some(hwnd), LIFE); } } }
}

/// Gives a dialog or notice the height its content took.
fn fit(hwnd: HWND, height: f32, scale: f32) {
    let Some((kind, wide)) = on(hwnd, |w| (w.kind, w.min.0)) else { return };
    let (w, h) = ((wide * scale).round() as i32, (height * scale).ceil() as i32);
    if matches!(kind, Kind::Main | Kind::Tool { .. }) || client(hwnd) == (w, h) { return; }
    let (mut now, monitors) = (RECT::default(), system::monitors());
    // SAFETY: plain window calls; nothing is borrowed.
    unsafe {
        let _ = GetWindowRect(hwnd, &mut now);
        let (cw, ch) = client(hwnd);
        let (w, h) = (w + width(now) - cw, h + self::height(now) - ch);
        let (x, y) = match kind {
            Kind::Notice { .. } => {
                let Some(m) = monitors.iter().find(|m| m.primary).or(monitors.first()) else { return };
                let gap = (12.0 * m.scale).round() as i32;
                (m.work.right - gap - w, m.work.bottom - gap - h)
            }
            // The middle stays where it is.
            _ => ((now.left + now.right - w) / 2, (now.top + now.bottom - h) / 2),
        };
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

// ---- place on screen

fn width(r: RECT) -> i32 { r.right - r.left }
fn height(r: RECT) -> i32 { r.bottom - r.top }

/// Windows draws no border at the left, right and bottom, but counts these pixels: a window at the screen edge lies a
/// little outside.
const BORDER: f32 = 8.0;

/// The saved place if its title bar can be reached there, else `size` in the middle of the primary monitor. Never
/// larger than the monitor, never beyond its edges.
fn place(saved: Option<Saved>, size: (f32, f32), min: (f32, f32), monitors: &[Monitor]) -> RECT {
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

fn holds(m: &Monitor, (x, y): (i32, i32)) -> bool { let r = m.whole; x >= r.left && x < r.right && y >= r.top && y < r.bottom }

/// To the right of the pointer, or to its left when there is no room; all of it on this monitor.
fn beside((x, y): (i32, i32), (w, h): (i32, i32), m: &Monitor) -> RECT {
    let (work, gap) = (m.work, (16.0 * m.scale).round() as i32);
    let (w, h) = (w.min(width(work)), h.min(height(work)));
    let left = if x + gap + w <= work.right { x + gap } else { x - gap - w };
    let left = left.min(work.right - w).max(work.left);
    let top = (y - gap).min(work.bottom - h).max(work.top);
    RECT { left, top, right: left + w, bottom: top + h }
}

/// Where the window is, or would be when restored.
fn saved_place(hwnd: HWND, scale: f32) -> Saved {
    let (mut r, mut p) = (RECT::default(), WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() });
    // SAFETY: both structures live on this stack.
    let maximized = unsafe {
        let _ = GetWindowRect(hwnd, &mut r);
        let _ = GetWindowPlacement(hwnd, &mut p);
        let small = IsIconic(hwnd).as_bool();
        if small || IsZoomed(hwnd).as_bool() {
            // This rectangle is counted from the corner of the work area, not of the screen.
            let n = p.rcNormalPosition;
            let (dx, dy) = system::monitors().iter().find(|m| n.left >= m.whole.left && n.left < m.whole.right && n.top >= m.whole.top && n.top < m.whole.bottom)
                .map_or((0, 0), |m| (m.work.left - m.whole.left, m.work.top - m.whole.top));
            r = RECT { left: n.left + dx, top: n.top + dy, right: n.right + dx, bottom: n.bottom + dy };
        }
        IsZoomed(hwnd).as_bool() || small && p.flags.contains(WPF_RESTORETOMAXIMIZED)
    };
    Saved { x: r.left, y: r.top, w: width(r) as f32 / scale, h: height(r) as f32 / scale, scale, maximized }
}

fn scale_of(hwnd: HWND) -> f32 {
    // SAFETY: takes a handle, gives a number; 0 for a bad handle.
    unsafe { GetDpiForWindow(hwnd).max(96) as f32 / 96.0 }
}

fn client(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    // SAFETY: `r` lives on this stack.
    unsafe { let _ = GetClientRect(hwnd, &mut r); }
    (r.right, r.bottom)
}

/// Dark title bar and Mica or Acrylic, as the look says.
fn dress(hwnd: HWND) {
    let Some((dark, mica)) = host(|h| (h.look.theme.is_dark() as i32, h.look.mica)) else { return };
    let notice = on(hwnd, |w| matches!(w.kind, Kind::Notice { .. })) == Some(true);
    let backdrop = match (mica, notice) { (false, _) => 1_i32, (_, false) => 2, (_, true) => 3 }; // DWMSBT_NONE, _MAINWINDOW, _TRANSIENTWINDOW
    let round = 2_i32; // DWMWCP_ROUND
    let edge = if mica { -1 } else { 0 };
    // SAFETY: each attribute is a 4-byte number on this stack.
    let taken = unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
        if notice { let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const round).cast(), 4); }
        // Windows 10 and the first Windows 11 do not know it.
        let taken = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, (&raw const backdrop).cast(), 4).is_ok();
        let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS { cxLeftWidth: edge, cxRightWidth: edge, cyTopHeight: edge, cyBottomHeight: edge });
        taken
    };
    on(hwnd, |w| w.mica = mica && taken);
}

/// Everything again: size, scale or look changed.
fn update(hwnd: HWND) {
    let title = host(|h| h.windows.iter().find(|w| w.hwnd == hwnd).map(|w| HSTRING::from(w.view.title(h.look.lang)))).flatten();
    // SAFETY: plain window calls.
    unsafe {
        if let Some(t) = title { let _ = SetWindowTextW(hwnd, &t); }
        event(hwnd, Event::None);
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn close(hwnd: HWND) {
    let at = saved_place(hwnd, scale_of(hwnd));
    let accept = host(|h| h.windows.iter_mut().find(|w| w.hwnd == hwnd).and_then(|w| { w.view.closed(&mut h.app, at); w.accept.take() })).flatten();
    drop(accept);
    // SAFETY: a window of this thread; `WM_NCDESTROY` forgets it. The owner must be back before, or another program would
    // come to the front.
    unsafe {
        if let Ok(owner) = GetWindow(hwnd, GW_OWNER) { let _ = EnableWindow(owner, true); }
        let _ = DestroyWindow(hwnd);
    }
}

// ---- events

/// What must wait until nothing is borrowed.
#[derive(Default)]
struct After { events: Option<accesskit_windows::QueuedEvents>, ask: Option<Ask>, tip: Option<Option<(Rect, String)>>, height: f32, scale: f32 }

fn event(hwnd: HWND, e: Event) {
    let Some(after) = host(|h| h.pass(hwnd, e)).flatten() else { return };
    if let Some(events) = after.events { events.raise(); }
    if let Some(tip) = after.tip { show_tip(hwnd, tip, after.scale); }
    fit(hwnd, after.height, after.scale);
    match after.ask {
        Some(Ask::Menu { id, at, items, chosen }) => {
            let items: Vec<menu::Item> = items.into_iter().enumerate().map(|(i, text)| menu::Item { checked: i == chosen, ..menu::Item::new(text) }).collect();
            if let Some(i) = menu::popup(hwnd, &items, menu::Spot { clear: on_screen(hwnd, pixels(at, after.scale)), vertical: true }) { event(hwnd, Event::Picked(id, i)); }
        }
        Some(Ask::Edit { id, at, text }) => match edit_box::open(hwnd, pixels(at, after.scale), after.scale, &text) {
            Ok(edit) => { on(hwnd, |w| w.edit = Some((edit, id))); }
            Err(_) => event(hwnd, Event::Edited(id, false)),
        },
        Some(Ask::Close) => close(hwnd),
        None => {}
    }
}

/// Closes the text box, if there is one, and gives its text to the field.
fn end_edit(hwnd: HWND, how: usize) {
    let Some((edit, id)) = on(hwnd, |w| w.edit.take()).flatten() else { return };
    let text = edit_box::close(edit);
    on(hwnd, |w| w.state.typed = text);
    event(hwnd, Event::Edited(id, how != edit_box::DROP));
    match how { edit_box::NEXT => event(hwnd, Event::Key(Key::Tab)), edit_box::BACK => event(hwnd, Event::Key(Key::BackTab)), edit_box::ENTER => event(hwnd, Event::Enter), _ => {} }
}

impl Host {
    fn pass(&mut self, hwnd: HWND, e: Event) -> Option<After> {
        let Self { app, look, text, windows, .. } = self;
        let w = windows.iter_mut().find(|w| w.hwnd == hwnd)?;
        let env = Env { text: text.as_ref()?, theme: &look.theme, lang: look.lang, scale: w.scale };
        let Win { state, view, scale, .. } = w;
        let (cw, ch) = client(hwnd);
        for r in state.handle(env, (cw as f32 / *scale, ch as f32 / *scale), e, &mut |ui| view.ui(ui, app)) {
            // SAFETY: only marks a part of the window; the message to paint it comes later.
            unsafe { let _ = InvalidateRect(Some(hwnd), Some(&pixels(r, *scale)), false); }
        }
        let new_tip = w.state.tip.as_ref().map(|t| t.0);
        let tip = (new_tip != w.tipped).then(|| w.state.tip.take().map(|t| (t.1, t.2)));
        w.tipped = new_tip;
        let title = w.view.title(look.lang);
        let events = w.access.update_if_active(|| access::tree(w.state.nodes(), w.state.focused(), w.scale, &title));
        Some(After { events, ask: w.state.ask.take(), tip, height: w.state.height, scale: w.scale })
    }

    fn paint(&mut self, hwnd: HWND, dc: HDC, dirty: RECT) {
        let Self { app, look, text, windows, .. } = self;
        let (Some(w), Some(text)) = (windows.iter_mut().find(|w| w.hwnd == hwnd), text) else { return };
        let env = Env { text, theme: &look.theme, lang: look.lang, scale: w.scale };
        let (cw, ch) = client(hwnd);
        let Win { state, view, scale, mica, kind, .. } = w;
        let size = (cw as f32 / *scale, ch as f32 / *scale);
        let back = match (kind, *mica) { (Kind::Notice { .. }, m) => look.theme.popup.fade(if m { 0.85 } else { 1.0 }), (_, true) => Color::CLEAR, _ => look.theme.window };
        canvas::paint(dc, dirty, *scale, back, text, &mut |c| state.draw(env, size, c, &mut |ui| view.ui(ui, app)));
    }
}

/// All pixels that `r` touches.
fn pixels(r: Rect, scale: f32) -> RECT {
    RECT { left: (r.x * scale).floor() as i32, top: (r.y * scale).floor() as i32, right: (r.right() * scale).ceil() as i32, bottom: (r.bottom() * scale).ceil() as i32 }
}

fn on_screen(hwnd: HWND, r: RECT) -> RECT {
    let mut p = POINT { x: r.left, y: r.top };
    // SAFETY: `p` lives on this stack.
    unsafe { let _ = ClientToScreen(hwnd, &mut p); }
    RECT { left: p.x, top: p.y, right: p.x + width(r), bottom: p.y + height(r) }
}

/// Moves the tooltip of the window to a new place, or takes it away. Windows shows it when the pointer rests there.
fn show_tip(hwnd: HWND, tip: Option<(Rect, String)>, scale: f32) {
    let old = on(hwnd, |w| w.tip).flatten();
    if old.is_none() && tip.is_none() { return; }
    let dark = host(|h| h.look.theme.is_dark()).unwrap_or(false);
    // SAFETY: `info` and the text it points to outlive the two messages; the tooltip copies the text.
    unsafe {
        let Ok(tips) = old.map_or_else(|| CreateWindowExW(WS_EX_TOPMOST, TOOLTIPS_CLASSW, None, WS_POPUP | WINDOW_STYLE(TTS_NOPREFIX), 0, 0, 0, 0, Some(hwnd), None, None, None), Ok) else { return };
        on(hwnd, |w| w.tip = Some(tips));
        let mut info = TTTOOLINFOW { cbSize: size_of::<TTTOOLINFOW>() as u32, uFlags: TTF_SUBCLASS, hwnd, uId: 1, ..Default::default() };
        SendMessageW(tips, TTM_DELTOOLW, None, Some(LPARAM((&raw const info) as isize)));
        let Some((at, text)) = tip else { return };
        let _ = SetWindowTheme(tips, if dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, None);
        let mut text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        (info.rect, info.lpszText) = (pixels(at, scale), PWSTR(text.as_mut_ptr()));
        SendMessageW(tips, TTM_ADDTOOLW, None, Some(LPARAM((&raw const info) as isize)));
    }
}

fn key(code: u16) -> Option<Key> {
    Some(match VIRTUAL_KEY(code) {
        // SAFETY: the state of Shift that belongs to this message.
        VK_TAB => if unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 { Key::BackTab } else { Key::Tab },
        VK_RETURN => Key::Enter,
        VK_SPACE => Key::Space,
        VK_ESCAPE => Key::Escape,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        VK_UP => Key::Up,
        VK_DOWN => Key::Down,
        VK_HOME => Key::Home,
        VK_END => Key::End,
        VK_PRIOR => Key::PageUp,
        VK_NEXT => Key::PageDown,
        VK_DELETE => Key::Delete,
        _ => return None,
    })
}

/// The pointer position in a mouse message, in DIPs.
fn point(hwnd: HWND, l: LPARAM) -> Pt {
    let s = on(hwnd, |w| w.scale).unwrap_or(1.0);
    Pt { x: l.0 as i16 as f32 / s, y: (l.0 >> 16) as i16 as f32 / s }
}

/// DIPs for one notch of the mouse wheel.
const NOTCH: f32 = 60.0;

unsafe extern "system" fn procedure(hwnd: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: called by Windows for our windows on the thread that made them, with the meaning of `w` and `l` that each
    // message documents.
    unsafe {
        match m {
            WM_PAINT => {
                let mut p = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut p);
                host(|h| h.paint(hwnd, dc, p.rcPaint));
                let _ = EndPaint(hwnd, &p);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEMOVE => {
                if on(hwnd, |w| std::mem::replace(&mut w.tracked, true)) == Some(false) {
                    hold(hwnd, true);
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 });
                }
                event(hwnd, Event::Move(point(hwnd, l)));
            }
            WM_MOUSELEAVE => { on(hwnd, |w| w.tracked = false); event(hwnd, Event::Leave); hold(hwnd, false); }
            WM_TIMER if w.0 == LIFE => close(hwnd),
            // Windows takes the Acrylic away from an inactive window, and a notice is never active.
            WM_NCACTIVATE if on(hwnd, |w| matches!(w.kind, Kind::Notice { .. })) == Some(true) => return DefWindowProcW(hwnd, m, WPARAM(1), LPARAM(-1)),
            WM_MOUSEACTIVATE if on(hwnd, |w| matches!(w.kind, Kind::Notice { .. })) == Some(true) => return LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                end_edit(hwnd, edit_box::KEEP);
                // A notice must not become the active window.
                if on(hwnd, |w| matches!(w.kind, Kind::Notice { .. })) == Some(false) { let _ = SetFocus(Some(hwnd)); }
                SetCapture(hwnd);
                let p = point(hwnd, l);
                event(hwnd, if m == WM_LBUTTONDOWN { Event::Down(p) } else { Event::Double(p) });
            }
            WM_LBUTTONUP => {
                // In this order, or losing the capture would count as a drag that was broken off.
                event(hwnd, Event::Up(point(hwnd, l)));
                let _ = ReleaseCapture();
            }
            WM_CAPTURECHANGED => event(hwnd, Event::Cancel),
            WM_MOUSEWHEEL => {
                let mut p = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
                let _ = ScreenToClient(hwnd, &mut p);
                end_edit(hwnd, edit_box::KEEP); // it would stay where it is
                let s = on(hwnd, |w| w.scale).unwrap_or(1.0);
                event(hwnd, Event::Scroll(Pt { x: p.x as f32 / s, y: p.y as f32 / s }, (w.0 >> 16) as i16 as f32 / -120.0 * NOTCH));
            }
            WM_KEYDOWN => if let Some(k) = key(w.0 as u16) { event(hwnd, Event::Key(k)); },
            WM_SETFOCUS | WM_KILLFOCUS => {
                // A question that waited for the user to come back.
                if m == WM_SETFOCUS { app(|a| if !a.scan.fresh.is_empty() { a.wake(); }); }
                if let Some(e) = on(hwnd, |w| w.access.update_window_focus_state(m == WM_SETFOCUS)).flatten() { e.raise(); }
            }
            WM_SIZE if w.0 as u32 != SIZE_MINIMIZED => {
                end_edit(hwnd, edit_box::KEEP);
                update(hwnd);
            }
            WM_DPICHANGED => {
                on(hwnd, |win| win.scale = (w.0 & 0xFFFF) as f32 / 96.0);
                let r = &*(l.0 as *const RECT);
                let _ = SetWindowPos(hwnd, None, r.left, r.top, width(*r), height(*r), SWP_NOZORDER | SWP_NOACTIVATE);
                update(hwnd);
            }
            WM_GETMINMAXINFO => {
                if let Some((w, h)) = on(hwnd, |w| (w.min.0 * w.scale, w.min.1 * w.scale)) { (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: w as i32, y: h as i32 }; }
            }
            WM_GETOBJECT => {
                let answer = host(|h| {
                    let win = h.windows.iter_mut().find(|w| w.hwnd == hwnd)?;
                    let tree = access::tree(win.state.nodes(), win.state.focused(), win.scale, &win.view.title(h.look.lang));
                    win.access.handle_wm_getobject(w, l, &mut access::First(Some(tree)))
                }).flatten();
                return match answer { Some(a) => a.into(), None => DefWindowProcW(hwnd, m, w, l) };
            }
            access::WM_ACTION => {
                let id = Id(w.0 as u64);
                match access::act(l) {
                    access::Act::Press => event(hwnd, Event::Press(id)),
                    access::Act::Focus => { end_edit(hwnd, edit_box::KEEP); let _ = SetFocus(Some(hwnd)); event(hwnd, Event::Focus(id)); }
                    access::Act::Key(k) => { event(hwnd, Event::Focus(id)); event(hwnd, Event::Key(k)); }
                }
            }
            edit_box::WM_CLOSE_EDIT if on(hwnd, |w| w.edit.is_some_and(|e| e.0.0 as isize == l.0)) == Some(true) => end_edit(hwnd, w.0),
            WM_CTLCOLOREDIT => if let Some((text, back)) = host(|h| (h.look.theme.text, h.look.theme.field_edit)) { return edit_box::colors(HDC(w.0 as _), text, back); },
            WM_CLOSE => close(hwnd),
            WM_NCDESTROY => {
                // Dropped outside the borrow: the accessibility tree says goodbye to its clients.
                let gone = host(|h| {
                    let gone: Vec<Win> = h.windows.extract_if(.., |w| w.hwnd == hwnd).collect();
                    (gone, if h.windows.is_empty() { h.text.take() } else { None })
                });
                drop(gone);
                return DefWindowProcW(hwnd, m, w, l);
            }
            _ => return DefWindowProcW(hwnd, m, w, l),
        }
        LRESULT(0)
    }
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
