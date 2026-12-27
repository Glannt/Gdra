//! The image editor's changes to the pixels, and the size they give.
use crate::domain::registry::EditParams;
use image::{imageops::FilterType, DynamicImage};

/// Applies editor parameters (S04) in a fixed order: resize, rotate, flip, grayscale.
pub fn apply(img: DynamicImage, p: &EditParams) -> DynamicImage {
    let (w, h) = (img.width(), img.height());
    let mut img = if p.max_side > 0 && w.max(h) > p.max_side {
        img.resize(p.max_side, p.max_side, FilterType::Lanczos3)
    } else if p.max_side == 0 && p.scale_pct != 100 {
        let s = |v: u32| ((v as u64 * p.scale_pct as u64 / 100) as u32).max(1);
        img.resize_exact(s(w), s(h), FilterType::Lanczos3)
    } else { img };
    img = match p.rotate { 90 => img.rotate90(), 180 => img.rotate180(), 270 => img.rotate270(), _ => img };
    if p.flip_h { img = img.fliph(); }
    if p.flip_v { img = img.flipv(); }
    if p.gray { img = DynamicImage::ImageLuma8(img.to_luma8()); }
    img
}

/// Size `apply` gives a `w`×`h` image, without decoding it (the editor shows it next to the preview).
pub fn size(w: u32, h: u32, p: &EditParams) -> (u32, u32) {
    let (w, h) = if p.max_side > 0 && w.max(h) > p.max_side {
        // Same rounding as `DynamicImage::resize` (fit inside the box, keep the aspect ratio).
        let r = p.max_side as f64 / w.max(h) as f64;
        (((w as f64 * r).round() as u32).max(1), ((h as f64 * r).round() as u32).max(1))
    } else if p.max_side == 0 && p.scale_pct != 100 {
        let s = |v: u32| ((v as u64 * p.scale_pct as u64 / 100) as u32).max(1);
        (s(w), s(h))
    } else { (w, h) };
    if p.rotate % 180 == 90 { (h, w) } else { (w, h) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::pixels::Pixels;

    #[test]
    fn size_matches_apply() {
        let img = DynamicImage::new_rgb8(301, 117);
        for p in [
            EditParams { scale_pct: 37, rotate: 90, ..EditParams::default() },
            EditParams { max_side: 100, rotate: 270, ..EditParams::default() },
            EditParams { max_side: 1000, ..EditParams::default() },
            EditParams { rotate: 180, flip_h: true, ..EditParams::default() },
        ] {
            let out = apply(img.clone(), &p);
            assert_eq!(size(301, 117, &p), (out.width(), out.height()), "{p:?}");
        }
    }

    #[test]
    fn the_editor_shows_what_the_file_becomes() {
        let img = DynamicImage::ImageRgb8(image::RgbImage::from_fn(7, 4, |x, y| image::Rgb([(x * 36) as u8, (y * 60) as u8, (x * y * 9) as u8])));
        let pixels = |i: DynamicImage| Pixels::of_rgba(i.width(), i.height(), i.into_rgba8().into_raw()).unwrap();
        let shown = pixels(img.clone());
        for rotate in [0, 90, 180, 270] {
            for n in 0..8 {
                let p = EditParams { rotate, flip_h: n & 1 > 0, flip_v: n & 2 > 0, gray: n & 4 > 0, ..EditParams::NONE };
                assert_eq!(shown.edited(&p), pixels(apply(img.clone(), &p)), "{p:?}");
            }
        }
    }

    /// AC-69: 100 ms, here in a debug build with the pixels of a screen at 150 %.
    #[test]
    fn the_editor_follows_at_once() {
        let big = Pixels::new(507, 507, vec![0; 507 * 507 * 4]).unwrap();
        let t = std::time::Instant::now();
        big.edited(&EditParams { rotate: 90, flip_h: true, gray: true, ..EditParams::NONE });
        assert!(t.elapsed().as_millis() < 100, "{:?}", t.elapsed());
    }
}
