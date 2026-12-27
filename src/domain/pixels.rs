//! A picture ready to be drawn, on its way from a worker to a window.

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
    pub fn width(&self) -> u32 { self.width }
    pub fn height(&self) -> u32 { self.height }
    pub fn data(&self) -> &[u8] { &self.data }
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
