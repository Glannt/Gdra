//! A picture ready to be drawn, on its way from a worker to a window, and what the settings of the editor make of it.
use super::registry::EditParams;

/// Premultiplied BGRA rows without padding.
#[derive(Debug, Clone, PartialEq)]
pub struct Pixels { width: u32, height: u32, data: Vec<u8> }

impl Pixels {
    /// `None` when the size and the data do not agree, or a colour is stronger than its alpha allows (drawing relies on that).
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Option<Self> {
        let fits = width > 0 && height > 0 && (width as u64 * height as u64).checked_mul(4) == Some(data.len() as u64);
        (fits && data.as_chunks::<4>().0.iter().all(|[b, g, r, a]| b.max(g).max(r) <= a)).then_some(Self { width, height, data })
    }
    /// From RGBA as decoders give it.
    pub fn of_rgba(width: u32, height: u32, mut data: Vec<u8>) -> Option<Self> {
        for p in data.as_chunks_mut::<4>().0 {
            let times = |c: u8| ((c as u32 * p[3] as u32 + 127) / 255) as u8;
            *p = [times(p[2]), times(p[1]), times(p[0]), p[3]];
        }
        Self::new(width, height, data)
    }
    /// Turned, mirrored and made grey as `engine::edit` does it with the file. The size setting changes nothing here.
    pub fn edited(&self, p: &EditParams) -> Self {
        let (w, h) = (self.width as usize, self.height as usize);
        let (new_w, new_h) = if p.rotate % 180 == 90 { (h, w) } else { (w, h) };
        let from = self.data.as_chunks::<4>().0;
        let mut data = Vec::with_capacity(self.data.len());
        for y in 0..new_h {
            let y = if p.flip_v { new_h - 1 - y } else { y };
            for x in 0..new_w {
                let x = if p.flip_h { new_w - 1 - x } else { x };
                let [b, g, r, a] = from[match p.rotate { 90 => (h - 1 - x) * w + y, 180 => (h - 1 - y) * w + w - 1 - x, 270 => x * w + w - 1 - y, _ => y * w + x }];
                let grey = ((2126 * r as u32 + 7152 * g as u32 + 722 * b as u32 + 5_000) / 10_000) as u8;
                data.extend(if p.gray { [grey, grey, grey, a] } else { [b, g, r, a] });
            }
        }
        Self { width: new_w as u32, height: new_h as u32, data }
    }
    pub fn width(&self) -> u32 { self.width }
    pub fn height(&self) -> u32 { self.height }
    pub fn data(&self) -> &[u8] { &self.data }
}

/// Size `engine::edit::apply` gives a `w`×`h` image, without decoding it (the editor shows it next to the preview).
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

    #[test]
    fn only_what_can_be_drawn_is_accepted() {
        assert!(Pixels::new(1, 2, vec![0, 5, 9, 9, 0, 0, 0, 0]).is_some());
        for (w, h, len) in [(1, 1, 3), (1, 1, 5), (2, 2, 4), (0, 0, 0), (0, 9, 0), (u32::MAX, u32::MAX, 4), (1 << 31, 2, 0)] { assert!(Pixels::new(w, h, vec![0; len]).is_none(), "{w} {h} {len}"); }
        assert!(Pixels::new(1, 1, vec![0, 0, 10, 9]).is_none(), "red above alpha");
    }

    #[test]
    fn rgba_is_turned_round_and_multiplied() {
        assert_eq!(Pixels::of_rgba(2, 1, vec![255, 128, 0, 255, 255, 100, 0, 51]).unwrap().data(), [0, 128, 255, 255, 0, 20, 51, 51]);
    }
}
