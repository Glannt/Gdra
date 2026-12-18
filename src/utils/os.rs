use std::{path::Path, process::Command};

/// Opens a folder in the system file manager.
pub fn open(path: &Path) {
    #[cfg(target_os = "windows")] let _ = Command::new("explorer").arg(path).spawn();
    #[cfg(target_os = "macos")] let _ = Command::new("open").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))] let _ = Command::new("xdg-open").arg(path).spawn();
}

/// Shows a file selected in the file manager (falls back to opening its folder).
pub fn reveal(path: &Path) {
    #[cfg(target_os = "windows")] let _ = Command::new("explorer").arg("/select,").arg(path).spawn();
    #[cfg(target_os = "macos")] let _ = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(all(unix, not(target_os = "macos")))] if let Some(p) = path.parent() { open(p); }
}

/// Primary monitor's usable area (taskbar excluded), in egui points.
#[cfg(windows)]
pub fn work_area(pixels_per_point: f32) -> Option<eframe::egui::Rect> {
    use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA}};
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: SPI_GETWORKAREA writes one RECT into the buffer we pass.
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut r as *mut RECT).cast(), 0) };
    let p = |x: i32| x as f32 / pixels_per_point;
    (ok != 0).then(|| eframe::egui::Rect::from_min_max(eframe::egui::pos2(p(r.left), p(r.top)), eframe::egui::pos2(p(r.right), p(r.bottom))))
}

#[cfg(not(windows))]
pub fn work_area(_pixels_per_point: f32) -> Option<eframe::egui::Rect> { None }
