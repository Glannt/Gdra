//! What Windows is set to (theme, language, monitors), the sign-in list, and opening things in Explorer.
use super::wide;
use std::{path::Path, process::Command};
use windows::{Wdk::System::SystemServices::RtlGetVersion, Win32::{
    Foundation::{ERROR_SUCCESS, FILETIME, LPARAM, RECT, SYSTEMTIME},
    Globalization::{GEO_LATITUDE, GEOCLASS_NATION, GetGeoInfoW, GetUserGeoID, GetUserPreferredUILanguages, MUI_LANGUAGE_NAME},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, GetSysColor, HDC, HMONITOR, MONITORINFO, SYS_COLOR_INDEX},
    System::{Memory::{HeapOptimizeResources, HeapSetInformation}, Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW}, SystemInformation::{GetLocalTime, OSVERSIONINFOW}, Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}},
    UI::{Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW}, HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI}, WindowsAndMessaging::{MONITORINFOF_PRIMARY, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW}},
}, core::{BOOL, PCWSTR, PWSTR, w}};

/// Build number of Windows; 22000 and up is Windows 11.
pub fn build() -> u32 {
    let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: `v` says its own size.
    unsafe { let _ = RtlGetVersion(&mut v); }
    v.dwBuildNumber
}

/// Gives Windows the memory that the heaps of this process keep for later. They keep a lot after many blocks of one size
/// came and went, such as ten thousand paths or the texts of a window. Takes less than a millisecond.
pub fn free_heaps() {
    let how = [1_u32, 0]; // HEAP_OPTIMIZE_RESOURCES_INFORMATION: its version, no flags
    // SAFETY: `how` is as long as said; without a heap it is for all.
    unsafe { let _ = HeapSetInformation(None, HeapOptimizeResources, Some(how.as_ptr().cast()), size_of_val(&how)); }
}

// ---- appearance

fn personalize(name: PCWSTR) -> Option<u32> {
    let (mut value, mut size) = (0_u32, 4);
    // SAFETY: `value` has room for the 4 bytes that `size` promises.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) };
    (r == ERROR_SUCCESS).then_some(value)
}
pub fn apps_are_dark() -> bool { personalize(w!("AppsUseLightTheme")) == Some(0) }
pub fn transparency_is_on() -> bool { personalize(w!("EnableTransparency")) != Some(0) }

pub fn high_contrast() -> bool {
    let mut h = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    // SAFETY: `h` says its own size.
    unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, h.cbSize, Some((&raw mut h).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok() && h.dwFlags.contains(HCF_HIGHCONTRASTON) }
}

/// A colour of the Windows theme as 0xRRGGBB.
pub fn color(index: SYS_COLOR_INDEX) -> u32 {
    // SAFETY: takes a number, gives a number.
    let bgr = unsafe { GetSysColor(index) };
    (bgr & 0xFF) << 16 | bgr & 0xFF00 | bgr >> 16 & 0xFF
}

/// Windows shows its own texts in Vietnamese.
pub fn speaks_vietnamese() -> bool {
    let (mut count, mut text, mut len) = (0, [0_u16; 256], 256);
    // SAFETY: `len` is the room in `text`.
    let known = unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(text.as_mut_ptr())), &mut len).is_ok() };
    known && String::from_utf16_lossy(&text[..2]).eq_ignore_ascii_case("vi")
}

/// A moment on the clock of this PC.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Local { pub year: u16, pub month: u16, pub day: u16, pub hour: u16, pub minute: u16 }

impl Local { pub fn date(&self) -> (u16, u16, u16) { (self.year, self.month, self.day) } }

/// `seconds` since 1970, with the summer time of that day.
pub fn local(seconds: u64) -> Local {
    let ticks = seconds.saturating_add(11_644_473_600).saturating_mul(10_000_000); // since 1601, in 100 ns
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all pointers are to this stack.
    unsafe {
        let _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }, &mut utc);
        if SystemTimeToTzSpecificLocalTime(None, &utc, &mut here).is_err() { here = utc; }
    }
    Local { year: here.wYear, month: here.wMonth, day: here.wDay, hour: here.wHour, minute: here.wMinute }
}

/// Month on the clock of this PC, 1 to 12.
pub fn month() -> u32 {
    // SAFETY: only asks.
    unsafe { GetLocalTime() }.wMonth as u32
}

/// The region of Windows lies south of the equator, where the seasons are the other way round.
pub fn is_south() -> bool {
    let mut text = [0_u16; 32];
    // SAFETY: Windows writes no further than the buffer.
    let n = unsafe { GetGeoInfoW(GetUserGeoID(GEOCLASS_NATION), GEO_LATITUDE, Some(&mut text), 0) };
    String::from_utf16_lossy(&text[..(n as usize).saturating_sub(1).min(text.len())]).trim().starts_with('-')
}

// ---- monitors

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Monitor { pub whole: RECT, /** Without the taskbar. */ pub work: RECT, pub scale: f32, pub primary: bool }

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(m: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut dpi, mut same) = (96, 96);
        // SAFETY: `list` is the vector below, which waits for this call; the other pointers are to this stack.
        unsafe {
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
            if GetMonitorInfoW(m, &mut info).as_bool() {
                (*(list.0 as *mut Vec<Monitor>)).push(Monitor { whole: info.rcMonitor, work: info.rcWork, scale: dpi as f32 / 96.0, primary: info.dwFlags & MONITORINFOF_PRIMARY != 0 });
            }
        }
        true.into()
    }
    let mut list: Vec<Monitor> = Vec::new();
    // SAFETY: `add` runs only during this call.
    unsafe { let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM((&raw mut list) as isize)); }
    list
}

// ---- start with Windows: the same entry as v0.4.0

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("Gdra");
/// Opens no window; the sign-in entry has it.
pub const MINIMIZED: &str = "--minimized";

fn run_command(exe: &Path) -> String { format!("\"{}\" {MINIMIZED}", exe.display()) }

pub fn starts_with_windows() -> bool {
    // SAFETY: only asks whether the value is there.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, NAME, RRF_RT_REG_SZ, None, None, None) == ERROR_SUCCESS }
}

/// True when Windows took the change.
pub fn start_with_windows(on: bool, exe: &Path) -> bool {
    let command = wide(&run_command(exe));
    // SAFETY: the length in bytes is that of `command`, its closing 0 included.
    let error = unsafe {
        if on { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, NAME, REG_SZ.0, Some(command.as_ptr().cast()), size_of_val(&command[..]) as u32) } else { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME) }
    };
    error == ERROR_SUCCESS
}

// ---- Explorer

/// Opens a folder, or a file in its program. Explorer does it, so none of its code is loaded here.
pub fn open(path: &Path) { let _ = Command::new("explorer").arg(path).spawn(); }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_in_entry_survives_spaces() {
        assert_eq!(run_command(Path::new(r"C:\Program Files\Gdra\Gdra.exe")), r#""C:\Program Files\Gdra\Gdra.exe" --minimized"#);
    }

    #[test]
    fn windows_answers() {
        assert!(build() >= 10_240, "{}", build());
        let (now, then) = (crate::app::now(), std::time::Instant::now());
        assert_eq!(local(now).month as u32, month());
        assert!(local(1_800_000_000).year == 2027 && then.elapsed().as_millis() < 50);
        local(u64::MAX); // from a damaged history file
        let all = monitors();
        assert_eq!(all.iter().filter(|m| m.primary).count(), 1, "{all:?}");
        for m in all { assert!(m.scale >= 1.0 && m.work.right > m.work.left && m.work.bottom <= m.whole.bottom, "{m:?}"); }
    }
}
