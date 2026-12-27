//! Shapes, text and pictures in one band of a window's bitmap. Coordinates are DIPs of the window; the canvas knows the
//! monitor's scale and puts every edge on a whole pixel.
use super::text::{Align, Overflow, Style, Target, TextEngine, weights};
use std::ops::Range;
use tiny_skia::{FillRule, FilterQuality, Paint, Path, PathBuilder, Pattern, PixmapMut, PixmapRef, SpreadMode, Transform};
use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, HDC, SRCCOPY, SelectObject},
};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Pt { pub x: f32, pub y: f32 }

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self { Self { x, y, w, h } }
    pub fn right(self) -> f32 { self.x + self.w }
    pub fn bottom(self) -> f32 { self.y + self.h }
    pub fn center(self) -> Pt { Pt { x: self.x + self.w / 2.0, y: self.y + self.h / 2.0 } }
    pub fn is_empty(self) -> bool { self.w <= 0.0 || self.h <= 0.0 }
    pub fn contains(self, p: Pt) -> bool { p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom() }
    /// Smaller by `x` on the left and right and by `y` above and below.
    pub fn inset(self, x: f32, y: f32) -> Self { Self::new(self.x + x, self.y + y, self.w - 2.0 * x, self.h - 2.0 * y) }
    /// Empty (zero size) when they do not touch.
    pub fn intersect(self, o: Self) -> Self {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Self::new(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }
    /// A box of `w` x `h` at the right edge, centred between top and bottom.
    pub fn at_right(self, w: f32, h: f32) -> Self { Self::new(self.right() - w, self.y + (self.h - h) / 2.0, w, h) }
    /// The same for the left edge.
    pub fn at_left(self, w: f32, h: f32) -> Self { Self::new(self.x, self.y + (self.h - h) / 2.0, w, h) }
    /// What is left after taking `w` away on that side.
    pub fn cut_left(self, w: f32) -> Self { Self::new(self.x + w, self.y, (self.w - w).max(0.0), self.h) }
    pub fn cut_right(self, w: f32) -> Self { Self::new(self.x, self.y, (self.w - w).max(0.0), self.h) }
}

/// Stored as blue, green, red, alpha: the bitmap is BGRA and tiny-skia writes RGBA, so red and blue change places here.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Color([u8; 4]);

impl Color {
    pub const CLEAR: Self = Self([0; 4]);
    /// `rgb` as 0xRRGGBB, `alpha` in percent.
    pub const fn new(rgb: u32, alpha: u8) -> Self { Self([rgb as u8, (rgb >> 8) as u8, (rgb >> 16) as u8, ((alpha as u32 * 255 + 50) / 100) as u8]) }
    pub(super) fn premultiplied(self) -> [u8; 4] {
        let [b, g, r, a] = self.0;
        let by = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
        [by(b), by(g), by(r), a]
    }
    fn rgb(self) -> [u8; 3] { [self.0[2], self.0[1], self.0[0]] }
    /// The solid colour this one gives over a solid `below`, for GDI: 0x00BBGGRR.
    pub(super) fn over(self, below: Self) -> u32 {
        let a = self.0[3] as u32;
        let [b, g, r] = std::array::from_fn(|i| (self.0[i] as u32 * a + below.0[i] as u32 * (255 - a) + 127) / 255);
        b << 16 | g << 8 | r
    }
    /// `part` of `other` in it, 0 to 1. Both are solid.
    pub fn mix(self, other: Self, part: f32) -> Self {
        Self(std::array::from_fn(|i| (self.0[i] as f32 + (other.0[i] as f32 - self.0[i] as f32) * part).round() as u8))
    }
    /// The same colour, less visible.
    pub fn fade(self, by: f32) -> Self { let [b, g, r, a] = self.0; Self([b, g, r, (a as f32 * by).round() as u8]) }
    fn paint(self) -> Paint<'static> {
        let mut p = Paint::default();
        let [b, g, r, a] = self.0;
        p.set_color_rgba8(b, g, r, a);
        p
    }
}

/// Corner radii above and below; a plain number means all four.
#[derive(Clone, Copy)]
pub struct Radius { pub top: f32, pub bottom: f32 }
impl From<f32> for Radius { fn from(r: f32) -> Self { Self { top: r, bottom: r } } }

/// A picture: premultiplied BGRA rows without padding.
pub struct Pixels { width: u32, height: u32, data: Vec<u8> }

impl Pixels {
    /// `None` when `data` is too short for the size.
    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Option<Self> {
        PixmapRef::from_bytes(&data, width, height)?;
        Some(Self { width, height, data })
    }
    pub fn size(&self) -> (f32, f32) { (self.width as f32, self.height as f32) }
}

pub struct Canvas<'a> {
    /// `width` pixels per row; the first pixel is `origin` of the window.
    buf: &'a mut [u8],
    width: i32,
    origin: (i32, i32),
    /// Pixel rows of the window that may be drawn. Scroll areas narrow it; there is no sideways clip.
    rows: Range<i32>,
    scale: f32,
    text: &'a TextEngine,
}

impl<'a> Canvas<'a> {
    /// `buf` holds whole BGRA rows of `width` pixels.
    pub fn new(buf: &'a mut [u8], width: i32, origin: (i32, i32), scale: f32, text: &'a TextEngine) -> Self {
        let height = buf.len() as i32 / (4 * width.max(1));
        Self { buf, width, origin, rows: origin.1..origin.1 + height, scale, text }
    }

    /// Draws only between the top and bottom of `r` from now on; give the answer to `unclip`.
    pub fn clip(&mut self, r: Rect) -> Range<i32> {
        let old = self.rows.clone();
        self.rows = self.px(r.y).max(old.start)..self.px(r.bottom()).min(old.end);
        old
    }
    pub fn unclip(&mut self, rows: Range<i32>) { self.rows = rows; }

    fn px(&self, v: f32) -> i32 { (v * self.scale).round() as i32 }
    /// A line of `w` DIPs in whole pixels, at least one.
    fn line(&self, w: f32) -> f32 { (w * self.scale).floor().max(1.0) }
    /// Edges on whole pixels, in pixels of the window. `None` when nothing of it can be seen.
    fn snap(&self, r: Rect) -> Option<Rect> {
        let (x0, y0, x1, y1) = (self.px(r.x), self.px(r.y), self.px(r.right()), self.px(r.bottom()));
        let seen = x1 > x0 && y1 > y0 && x1 > self.origin.0 && x0 < self.origin.0 + self.width && y1 > self.rows.start && y0 < self.rows.end;
        seen.then(|| Rect::new(x0 as f32, y0 as f32, (x1 - x0) as f32, (y1 - y0) as f32))
    }

    /// The bytes of the rows that may be drawn.
    fn visible(&mut self) -> Option<&mut [u8]> {
        let (first, end, row) = (self.rows.start - self.origin.1, self.rows.end - self.origin.1, self.width as usize * 4);
        if first < end { self.buf.get_mut(first as usize * row..end as usize * row) } else { None }
    }

    /// The same as a tiny-skia bitmap, and the way from window pixels to it.
    fn target(&mut self) -> Option<(PixmapMut<'_>, Transform)> {
        let (width, height) = (self.width as u32, self.rows.len() as u32);
        let move_by = Transform::from_translate(-self.origin.0 as f32, -self.rows.start as f32);
        Some((PixmapMut::from_bytes(self.visible()?, width, height)?, move_by))
    }

    fn draw(&mut self, path: Option<Path>, paint: &Paint, rule: FillRule) {
        if let (Some(path), Some((mut px, t))) = (path, self.target()) { px.fill_path(&path, paint, rule, t, None); }
    }

    /// A line along the top of `r`, equally thick wherever it lies.
    pub fn rule(&mut self, r: Rect, c: Color) {
        let y = self.px(r.y) as f32;
        self.fill(Rect { y: y / self.scale, h: self.line(1.0) / self.scale, ..r }, 0.0, c);
    }

    pub fn fill(&mut self, r: Rect, radius: impl Into<Radius>, c: Color) {
        let Some(r) = self.snap(r) else { return };
        let radius = scaled(radius.into(), self.scale);
        if radius.top <= 0.0 && radius.bottom <= 0.0 {
            if let (Some(r), Some((mut px, t))) = (skia(r), self.target()) { px.fill_rect(r, &c.paint(), t, None); }
            return;
        }
        let mut b = PathBuilder::new();
        round_rect(&mut b, r, radius);
        self.draw(b.finish(), &c.paint(), FillRule::Winding);
    }

    /// A line along the inside of the edge.
    pub fn stroke(&mut self, r: Rect, radius: impl Into<Radius>, width: f32, c: Color) {
        let Some(r) = self.snap(r) else { return };
        let (radius, width) = (scaled(radius.into(), self.scale), self.line(width));
        let mut b = PathBuilder::new();
        round_rect(&mut b, r, radius);
        round_rect(&mut b, r.inset(width, width), Radius { top: (radius.top - width).max(0.0), bottom: (radius.bottom - width).max(0.0) });
        self.draw(b.finish(), &c.paint(), FillRule::EvenOdd);
    }

    /// A disc. Not put on whole pixels, so a slider thumb does not wobble while it moves.
    pub fn dot(&mut self, center: Pt, diameter: f32, c: Color) { self.discs(center, &[diameter], c); }
    /// The outline of a disc, inside its edge.
    pub fn ring(&mut self, center: Pt, diameter: f32, width: f32, c: Color) {
        self.discs(center, &[diameter, diameter - 2.0 * self.line(width) / self.scale], c);
    }
    fn discs(&mut self, p: Pt, diameters: &[f32], c: Color) {
        let mut b = PathBuilder::new();
        for d in diameters { b.push_circle(p.x * self.scale, p.y * self.scale, d / 2.0 * self.scale); }
        self.draw(b.finish(), &c.paint(), FillRule::EvenOdd);
    }

    /// A free shape in DIPs (wheel, season).
    pub fn path(&mut self, p: &Path, c: Color) {
        let scale = self.scale;
        if let Some((mut px, t)) = self.target() { px.fill_path(p, &c.paint(), FillRule::Winding, t.pre_scale(scale, scale), None); }
    }

    /// Width and height of a text that may be this wide.
    pub fn measure(&self, s: &str, style: Style, width: f32) -> (f32, f32) { self.text.measure(s, style, width) }

    /// Text in `r`, centred between its top and bottom.
    pub fn text(&mut self, s: &str, style: Style, r: Rect, align: Align, overflow: Overflow, c: Color) {
        // The box may be flatter than its line of text, never by more than a line.
        if self.snap(r.inset(0.0, -style.line())).is_none() { return; }
        let (text, width, origin, scale) = (self.text, self.width, (self.origin.0, self.rows.start), self.scale);
        let Some(buf) = self.visible() else { return };
        let mut t = Target { buf, width, origin, scale, color: c.premultiplied(), weights: weights(c.rgb()) };
        text.draw
(&mut t, s, style, r, align, overflow);
    }

    /// The picture stretched over `dst`, but only the part inside `clip`.
    pub fn image(&mut self, img: &Pixels, dst: Rect, clip: Rect) {
        let (Some(to), Some(part)) = (self.snap(dst), self.snap(dst.intersect(clip)).and_then(skia)) else { return };
        let Some(source) = PixmapRef::from_bytes(&img.data, img.width, img.height) else { return };
        let fit = Transform::from_row(to.w / img.width as f32, 0.0, 0.0, to.h / img.height as f32, to.x, to.y);
        let shader = Pattern::new(source, SpreadMode::Pad, FilterQuality::Bilinear, 1.0, fit);
        if let Some((mut px, t)) = self.target() { px.fill_rect(part, &Paint { shader, ..Paint::default() }, t, None); }
    }
}

fn scaled(r: Radius, s: f32) -> Radius { Radius { top: r.top * s, bottom: r.bottom * s } }
fn skia(r: Rect) -> Option<tiny_skia::Rect> { tiny_skia::Rect::from_xywh(r.x, r.y, r.w, r.h) }

fn round_rect(b: &mut PathBuilder, r: Rect, radius: Radius) {
    if r.is_empty() { return; }
    let most = r.w.min(r.h) / 2.0;
    let (t, u) = (radius.top.min(most), radius.bottom.min(most));
    /// How far the control points of a quarter circle are from its corner, in radii.
    const K: f32 = 1.0 - 0.552_284_8;
    let (l, top, right, low) = (r.x, r.y, r.right(), r.bottom());
    b.move_to(l + t, top);
    b.line_to(right - t, top);
    b.cubic_to(right - t * K, top, right, top + t * K, right, top + t);
    b.line_to(right, low - u);
    b.cubic_to(right, low - u * K, right - u * K, low, right - u, low);
    b.line_to(l + u, low);
    b.cubic_to(l + u * K, low, l, low - u * K, l, low - u);
    b.line_to(l, top + t);
    b.cubic_to(l, top + t * K, l + t * K, top, l + t, top);
    b.close();
}

/// Highest band in pixels. A window needs this much of its bitmap at a time, whatever its size.
const BAND: i32 = 128;

/// Paints `dirty` in bands and copies each to `dc`. The bitmap lives only as long as this call. When Windows has no
/// memory for it nothing is drawn; the next paint tries again.
pub fn paint(dc: HDC, dirty: RECT, scale: f32, clear: Color, text: &TextEngine, draw: &mut dyn FnMut(Canvas)) {
    let (w, h) = (dirty.right - dirty.left, dirty.bottom - dirty.top);
    if w <= 0 || h <= 0 { return; }
    let step = BAND.min(h);
    let header = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -step, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
    let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
    // SAFETY: `bits` is the start of `w * step` 4-byte pixels that live until `DeleteObject`, and nobody else uses them.
    unsafe {
        let memory = CreateCompatibleDC(Some(dc));
        let mut bits = std::ptr::null_mut();
        if let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
            let old = SelectObject(memory, bitmap.into());
            for top in (dirty.top..dirty.bottom).step_by(step as usize) {
                let rows = step.min(dirty.bottom - top);
                let buf = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (w * rows * 4) as usize);
                fill_all(buf, clear);
                draw(Canvas::new(buf, w, (dirty.left, top), scale, text));
                let _ = BitBlt(dc, dirty.left, top, w, rows, Some(memory), 0, 0, SRCCOPY);
                let _ = GdiFlush(); // the copy must be done before the next band writes over the bitmap
            }
            SelectObject(memory, old);
            let _ = DeleteObject(bitmap.into());
        }
        let _ = DeleteDC(memory);
    }
}

/// Writes one colour over everything that was there.
pub(super) fn fill_all(buf: &mut [u8], c: Color) {
    let c = c.premultiplied();
    buf.as_chunks_mut::<4>().0.fill(c);
}
