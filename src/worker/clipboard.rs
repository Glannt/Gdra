//! Saves what is on the clipboard as a file. Read only when the user pressed the shortcut for it, and here, so that no
//! picture is ever in the memory of the resident.
use crate::files::transfer;
use std::path::{Path, PathBuf};
use windows::Win32::{Foundation::HGLOBAL, System::{DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard}, Memory::{GlobalLock, GlobalSize, GlobalUnlock}, Ole::{CF_DIB, CF_DIBV5, CF_UNICODETEXT, CLIPBOARD_FORMAT}}};

enum Clip { Image(image::RgbaImage), Text(String) }

/// `None` when there is neither a picture nor text.
pub fn save(folder: &Path) -> Option<Result<PathBuf, String>> {
    Some(match read()? { Clip::Image(i) => transfer::save_clipboard_image(&i, folder), Clip::Text(t) => transfer::save_clipboard_text(&t, folder) })
}

fn read() -> Option<Clip> {
    // Another program may be reading it at this moment.
    // SAFETY: opens, and closes below.
    if !(0..10).any(|_| unsafe { OpenClipboard(None) }.is_ok() || { std::thread::sleep(std::time::Duration::from_millis(30)); false }) { return None; }
    let clip = image().map(Clip::Image).or_else(|| text().map(Clip::Text));
    // SAFETY: this thread opened it.
    unsafe { let _ = CloseClipboard(); }
    clip
}

fn image() -> Option<image::RgbaImage> { [CF_DIBV5, CF_DIB].into_iter().filter_map(bytes).find_map(|b| from_dib(&b)) }

fn text() -> Option<String> {
    let units: Vec<u16> = bytes(CF_UNICODETEXT)?.as_chunks().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|c| *c != 0).collect();
    Some(String::from_utf16_lossy(&units)).filter(|s| !s.trim().is_empty())
}

fn bytes(format: CLIPBOARD_FORMAT) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open; the memory stays valid between lock and unlock and is as long as Windows says.
    unsafe {
        let h = HGLOBAL(GetClipboardData(format.0 as u32).ok()?.0);
        let p = GlobalLock(h) as *const u8;
        if p.is_null() { return None; }
        let copy = std::slice::from_raw_parts(p, GlobalSize(h)).to_vec();
        let _ = GlobalUnlock(h);
        Some(copy)
    }
}

/// Device-independent bitmap (header + pixels, as on the clipboard) to RGBA. 24- and 32-bit only; bounds-checked.
fn from_dib(b: &[u8]) -> Option<image::RgbaImage> {
    let u32_at = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let header = u32_at(0)? as usize;
    let width = u32_at(4)? as i32;
    let height = u32_at(8)? as i32;
    let bits = u16::from_le_bytes([*b.get(14)?, *b.get(15)?]);
    let compression = u32_at(16)?;
    if width <= 0 || height == 0 || !(bits == 24 || bits == 32) || !(compression == 0 || compression == 3) { return None; }
    let (w, h) = (width as usize, height.unsigned_abs() as usize);
    if w > 30_000 || h > 30_000 { return None; }
    // BI_BITFIELDS with the 40-byte header puts three masks after it; bigger headers hold them inside.
    let start = header + if compression == 3 && header == 40 { 12 } else { 0 };
    let stride = (w * bits as usize / 8).div_ceil(4) * 4;
    let px = b.get(start..start.checked_add(stride.checked_mul(h)?)?)?;
    let bpp = bits as usize / 8;
    let mut img = image::RgbaImage::new(w as u32, h as u32);
    let mut any_alpha = false;
    for y in 0..h {
        let row = &px[y * stride..];
        let ty = if height > 0 { h - 1 - y } else { y }; // positive height = bottom-up
        for x in 0..w {
            let p = &row[x * bpp..x * bpp + bpp];
            let a = if bpp == 4 { p[3] } else { 255 };
            any_alpha |= bpp == 4 && a != 0;
            img.put_pixel(x as u32, ty as u32, image::Rgba([p[2], p[1], p[0], a]));
        }
    }
    // Many apps leave the alpha byte at 0 for opaque 32-bit bitmaps.
    if bpp == 4 && !any_alpha { for p in img.pixels_mut() { p.0[3] = 255; } }
    Some(img)
}

#[cfg(test)]
mod tests {
    #[test]
    fn dib_bottom_up_24bit() {
        // 2×2, 24-bit, bottom-up: rows padded to 8 bytes. Bottom row first: blue, green; top row: red, white.
        let mut b = vec![0u8; 40];
        b[0] = 40; b[4] = 2; b[8] = 2; b[12] = 1; b[14] = 24;
        b.extend_from_slice(&[255, 0, 0, 0, 255, 0, 0, 0]);
        b.extend_from_slice(&[0, 0, 255, 255, 255, 255, 0, 0]);
        let img = super::from_dib(&b).unwrap();
        assert_eq!(img.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(img.get_pixel(1, 0).0, [255, 255, 255, 255]);
        assert_eq!(img.get_pixel(0, 1).0, [0, 0, 255, 255]);
        assert_eq!(img.get_pixel(1, 1).0, [0, 255, 0, 255]);
        for cut in 0..b.len() { assert!(super::from_dib(&b[..cut]).is_none()); }
    }
}
