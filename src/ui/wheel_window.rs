//! The wheel on screen: a layered window that never takes the focus, a drop target while files are dragged, and one timer
//! that runs only while something moves or is waited for. The bitmap exists only while the wheel is open.
use super::{canvas::{self, Canvas, Color, Pt}, i18n::Lang, text::TextEngine, theme::Theme, wheel::{Config, Outcome, Wheel}, wheel_paint, window};
use crate::{app::Command, domain::{context::FileContext, registry::Mode}, win::{hooks::{self, WHEEL_CLASS}, shell, system::{self, Monitor}}};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Instant};
use windows::{Win32::{Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, POINTL, RECT, SIZE, WPARAM},
    Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, HBITMAP, HDC, SelectObject},
    System::{Com::IDataObject, LibraryLoader::GetModuleHandleW, Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop, RevokeDragDrop}, SystemServices::MODIFIERKEYS_FLAGS},
    UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent}, WindowsAndMessaging::*},
}, core::{Ref, Result, implement}};

struct Open {
    hwnd: HWND,
    wheel: Wheel,
    text: Rc<TextEngine>,
    theme: Theme,
    lang: Lang,
    scale: f32,
    bitmap: Bitmap,
    /// Windows will tell when the pointer leaves.
    tracked: bool,
    /// OLE runs for this window.
    ole: bool,
}

thread_local! { static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) }; }

/// `None` when no wheel is open. `f` must not call anything that sends a message.
fn with<R>(f: impl FnOnce(&mut Open) -> R) -> Option<R> { OPEN.with(|o| o.try_borrow_mut().ok()?.as_mut().map(f)) }

pub fn is_open() -> bool { with(|_| ()).is_some() }

/// Opens it with its middle at `at`, moved in from the edge of that monitor. Without `files` it is for a drag and gives
/// them to `examine` as soon as the drag is over it.
pub fn open(at: (i32, i32), config: Config, files: Option<FileContext>, examine: fn(Vec<PathBuf>)) -> Result<()> {
    close();
    let Some((text, theme, lang)) = window::look() else { return Ok(()) };
    let (monitors, drag) = (system::monitors(), files.is_none());
    let (corner, scale) = place(at, &monitors);
    let side = (wheel_paint::SIZE * scale).round() as i32;
    // SAFETY: plain window calls on the thread of all windows; nothing is borrowed while they run.
    unsafe {
        let exe = GetModuleHandleW(None)?;
        // Fails when it is there already.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: exe.into(), hCursor: LoadCursorW(None, IDC_ARROW)?, lpszClassName: WHEEL_CLASS, ..Default::default() });
        let bitmap = Bitmap::new(side)?;
        let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW, WHEEL_CLASS, None, WS_POPUP, corner.0, corner.1, side, side, None, None, Some(exe.into()), None)?;
        OPEN.set(Some(Open { hwnd, wheel: Wheel::new(config, Mode::Convert, drag, files, Instant::now()), text, theme, lang, scale, bitmap, tracked: false, ole: false }));
        if !drag { hooks::wait_for_click(true); }
        // Without it nothing can be dropped here, and the wheel closes after the drag.
        if drag && OleInitialize(None).is_ok() {
            with(|o| o.ole = true);
            let _ = RegisterDragDrop(hwnd, &IDropTarget::from(Target { examine }));
        }
        show();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    Ok(())
}

pub fn close() {
    let Some(o) = OPEN.take() else { return };
    hooks::wait_for_click(false);
    // SAFETY: made by `open` on this thread.
    unsafe {
        if o.ole { let _ = RevokeDragDrop(o.hwnd); OleUninitialize(); }
        let _ = DestroyWindow(o.hwnd);
    }
}

/// The wheel key again.
pub fn cycle() { change(|w, now| { w.cycle(now); Outcome::Stay }); }
pub fn drag_ended() { change(|w, now| { w.drag_ended(now); Outcome::Stay }); }
/// What the dragged files are.
pub fn set_files(files: FileContext) { change(|w, _| { w.set_files(files); Outcome::Stay }); }

/// Top left corner and scale for a wheel around `at`.
fn place(at: (i32, i32), monitors: &[Monitor]) -> ((i32, i32), f32) {
    let holds = |r: &RECT| at.0 >= r.left && at.0 < r.right && at.1 >= r.top && at.1 < r.bottom;
    let Some(m) = monitors.iter().find(|m| holds(&m.whole)).or(monitors.first()) else { return (at, 1.0) };
    let side = (wheel_paint::SIZE * m.scale).round() as i32;
    let fit = |v: i32, low: i32, high: i32| (v - side / 2).min(high - side).max(low);
    ((fit(at.0, m.whole.left, m.whole.right), fit(at.1, m.whole.top, m.whole.bottom)), m.scale)
}

/// Lets something happen to the wheel, then shows it or does what was chosen.
fn change(f: impl FnOnce(&mut Wheel, Instant) -> Outcome) {
    match with(|o| f(&mut o.wheel, Instant::now())) {
        Some(Outcome::Stay) => show(),
        Some(Outcome::Close) => close(),
        Some(Outcome::Run(d)) => {
            let files = with(|o| o.wheel.files.take()).flatten();
            close();
            window::app(|a| a.later(Command::Picked(d, files)));
        }
        None => {}
    }
}

/// Paints, and sets the timer for the next change.
fn show() {
    with(|o| {
        let now = Instant::now();
        let Open { wheel, theme, text, scale, bitmap, .. } = o;
        let zoom = wheel_paint::zoom(wheel, now);
        // Smaller, but around the same middle.
        let shift = -(wheel_paint::SIZE / 2.0 * *scale * (1.0 - zoom)).round() as i32;
        let side = bitmap.side;
        let pixels = bitmap.pixels();
        canvas::fill_all(pixels, Color::CLEAR);
        wheel_paint::paint(&mut Canvas::new(pixels, side, (shift, shift), *scale * zoom, text), wheel, theme, o.lang, now);
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (255.0 * wheel.progress(now).0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
        // SAFETY: the bitmap is as large as said. Neither call sends a message to a window of ours.
        unsafe {
            let _ = GdiFlush();
            let _ = UpdateLayeredWindow(o.hwnd, None, None, Some(&SIZE { cx: side, cy: side }), Some(bitmap.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
            match wheel.sleep(now) {
                // Windows counts in steps of 15.6 ms and rounds up: 16 would become 31.
                Some(t) => { SetTimer(Some(o.hwnd), 1, if t.as_millis() <= 16 { USER_TIMER_MINIMUM } else { t.as_millis() as u32 }, None); }
                None => { let _ = KillTimer(Some(o.hwnd), 1); }
            }
        }
    });
}

/// Moves the pointer to `at`, in pixels of the window. True when an action is under it.
fn point(at: Option<(i32, i32)>) -> bool {
    let Some((changed, leaf)) = with(|o| {
        let middle = wheel_paint::SIZE / 2.0;
        let v = at.map(|(x, y)| Pt { x: x as f32 / o.scale - middle, y: y as f32 / o.scale - middle });
        (o.wheel.point(v, Instant::now()), o.wheel.leaf().is_some())
    }) else { return false };
    if changed { show(); }
    leaf
}

/// A square picture that GDI and we can both use.
struct Bitmap { dc: HDC, bitmap: HBITMAP, bits: *mut u8, side: i32 }

impl Bitmap {
    fn new(side: i32) -> Result<Self> {
        let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: side, biHeight: -side, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        // SAFETY: plain GDI calls; `drop` frees both.
        unsafe {
            let bitmap = CreateDIBSection(None, &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            SelectObject(dc, bitmap.into());
            Ok(Self { dc, bitmap, bits: bits.cast(), side })
        }
    }
    fn pixels(&mut self) -> &mut [u8] {
        // SAFETY: `side` rows of `side` 4-byte pixels that live as long as `self`.
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.side * self.side * 4) as usize) }
    }
}

impl Drop for Bitmap {
    // SAFETY: made in `new`. The bitmap can go only after the DC that holds it.
    fn drop(&mut self) { unsafe { let _ = DeleteDC(self.dc); let _ = DeleteObject(self.bitmap.into()); } }
}

// ---- drag and drop

#[implement(IDropTarget)]
struct Target { examine: fn(Vec<PathBuf>) }

/// Follows the pointer, and tells the source what a drop would do. Never "move": then Explorer would delete the files.
fn over(p: &POINTL, effect: *mut DROPEFFECT) {
    let mut p = POINT { x: p.x, y: p.y };
    // SAFETY: OLE gives a valid pointer; the window is ours.
    unsafe {
        if let Some(w) = with(|o| o.hwnd) { let _ = windows::Win32::Graphics::Gdi::ScreenToClient(w, &mut p); }
        let allowed = *effect;
        let ours = if allowed.contains(DROPEFFECT_COPY) { DROPEFFECT_COPY } else { allowed & DROPEFFECT_LINK };
        *effect = if point(Some((p.x, p.y))) { ours } else { DROPEFFECT_NONE };
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, data: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        if with(|o| o.wheel.files.is_none()) == Some(true) && let Some(d) = data.as_ref() { (self.examine)(shell::dragged(d)); }
        over(p, effect);
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> { over(p, effect); Ok(()) }
    fn DragLeave(&self) -> Result<()> { point(None); Ok(()) }
    fn Drop(&self, _: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, p: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        over(p, effect);
        // Not from here: closing takes this object away.
        if let Some(w) = with(|o| o.hwnd) { unsafe { let _ = PostMessageW(Some(w), WM_DROPPED, WPARAM(0), LPARAM(0)); } }
        Ok(())
    }
}

const WM_DROPPED: u32 = WM_APP;

unsafe extern "system" fn procedure(hwnd: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if with(|o| std::mem::replace(&mut o.tracked, true)) == Some(false) {
                // SAFETY: the structure lives on this stack.
                unsafe { let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 }); }
            }
            point(Some((l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)));
        }
        WM_MOUSELEAVE => { with(|o| o.tracked = false); point(None); }
        WM_LBUTTONUP => {
            point(Some((l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)));
            change(|w, now| if w.drag { Outcome::Stay } else { w.click(now) });
        }
        WM_TIMER => change(Wheel::tick),
        WM_DROPPED => change(|w, _| w.dropped()),
        // SAFETY: the values Windows gave.
        _ => return unsafe { DefWindowProcW(hwnd, m, w, l) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_opens_around_the_pointer_and_stays_on_that_monitor() {
        let monitor = |x: i32, w: i32, h: i32, scale, primary| { let r = RECT { left: x, top: 0, right: x + w, bottom: h }; Monitor { whole: r, work: r, scale, primary } };
        let two = [monitor(0, 1920, 1080, 1.0, true), monitor(-2560, 2560, 1440, 1.5, false)];
        assert_eq!(place((900, 500), &two), ((700, 300), 1.0));
        assert_eq!(place((5, 1075), &two), ((0, 680), 1.0), "a corner");
        assert_eq!(place((-5, 700), &two), ((-600, 400), 1.5), "the other monitor and its scale");
    }
}
