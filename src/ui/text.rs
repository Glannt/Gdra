//! Text with DirectWrite: it chooses fonts, breaks lines and makes the glyph masks; the blending is ours, because
//! only that works on a transparent (Mica) background without Direct2D.
use super::canvas::Rect;
use std::{cell::RefCell, collections::HashMap, ffi::c_void, hash::{DefaultHasher, Hash, Hasher}, mem::ManuallyDrop, rc::Rc};
use windows::{
    Win32::{Foundation::E_POINTER, Graphics::DirectWrite::*, System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW}},
    core::{BOOL, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, Ref, Result, implement, s, w},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Style { Caption, Body, Strong, Title, IconS, Icon, IconL }

impl Style {
    const ALL: [Self; 7] = [Self::Caption, Self::Body, Self::Strong, Self::Title, Self::IconS, Self::Icon, Self::IconL];
    fn is_icon(self) -> bool { matches!(self, Self::IconS | Self::Icon | Self::IconL) }
    pub fn size(self) -> f32 {
        match self { Self::Caption | Self::IconS => 12.0, Self::Body | Self::Strong => 14.0, Self::Icon => 16.0, Self::Title | Self::IconL => 20.0 }
    }
    /// Height of one line. Fixed, with room for Ấ and Ự.
    pub fn line(self) -> f32 {
        match self { Self::Caption => 16.0, Self::Body | Self::Strong => 20.0, Self::Title => 28.0, _ => self.size() }
    }
    /// From the top of a line. For body text less than the 80 % of the design, which put capitals 1 px below the middle of
    /// a button; at 100 % this is where the mockup has them. Icons fill their em square.
    fn baseline(self) -> f32 {
        match self { Self::Body | Self::Strong => 15.4, _ if self.is_icon() => self.line(), _ => self.line() * 0.8 }
    }
    fn weight(self) -> DWRITE_FONT_WEIGHT { if matches!(self, Self::Strong | Self::Title) { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_REGULAR } }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Align { Left, Center, Right }

/// What happens to text that is wider than its box.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Overflow {
    /// Goes on in the next line.
    Wrap,
    /// "A long na…"
    End,
    /// "C:\Users\…\photo.png": a path keeps its file name.
    Middle,
}

/// Where glyphs go: whole BGRA rows of `width` pixels, the first pixel is `origin` of the window.
pub struct Target<'a> { pub buf: &'a mut [u8], pub width: i32, pub origin: (i32, i32), pub scale: f32, /** Premultiplied. */ pub color: [u8; 4], pub weights: Weights }

/// Mask value to blend weight, for one text colour.
pub type Weights = [u8; 256];

/// Plain blending makes thin strokes too weak, so DirectWrite's own grayscale correction is done here: contrast 1 (less
/// for light text) and gamma 1.8, with the polynomial Microsoft uses in Windows Terminal. `rgb`: not premultiplied.
pub(super) fn weights([r, g, b]: [u8; 3]) -> Weights {
    let [r, g, b] = [r, g, b].map(|v| v as f32 / 255.0);
    let contrast = (3.0 - 4.0 * (0.30 * r + 0.59 * g + 0.11 * b)).clamp(0.0, 1.0);
    let light = 0.25 * r + 0.5 * g + 0.25 * b;
    const GAMMA: [f32; 4] = [0.1469 / 4.0, -0.8911 / 4.0, 1.4644 / 4.0, -0.3234 / 4.0];
    std::array::from_fn(|m| {
        let a = m as f32 / 255.0;
        let a = a * (contrast + 1.0) / (a * contrast + 1.0);
        let a = a + a * (1.0 - a) * ((GAMMA[0] * light + GAMMA[1]) * a + GAMMA[2] * light + GAMMA[3]);
        (a * 255.0).round() as u8
    })
}

/// Glyphs of one font in one line. `x` and `y`: the start of its baseline in the text, in DIPs.
struct Run { face: IDWriteFontFace, size: f32, x: f32, y: f32, glyphs: Vec<u16>, widths: Vec<f32>, offsets: Vec<DWRITE_GLYPH_OFFSET>, bidi: u32 }

/// Laid-out text. `w` and `h` are the size of the ink's lines. It keeps the glyphs and not the layout of DirectWrite,
/// which takes 16 KB even for one word.
#[derive(Clone)]
struct Laid { runs: Rc<[Run]>, w: f32, h: f32 }

#[derive(PartialEq, Eq, Hash)]
struct Key { text: u64, style: Style, /** Bits of the box width; infinity for one line that fits. */ width: u32, align: Align, overflow: Overflow }

/// About twice what a page needs. One takes less than 1 KB. When there are more, the map starts again.
const MOST_LAYOUTS: usize = 256;

pub struct TextEngine {
    factory: IDWriteFactory2,
    formats: [IDWriteTextFormat; Style::ALL.len()],
    recorder: IDWriteTextRenderer,
    /// Kept between runs so that painting does not allocate.
    mask: RefCell<Vec<u8>>,
    layouts: RefCell<HashMap<Key, Laid>>,
    /// Texts that did not fit and lost their end or middle.
    #[cfg(test)]
    pub cut: RefCell<Vec<String>>,
}

impl TextEngine {
    /// Loads dwrite.dll, so not before the first window opens.
    pub fn new() -> Result<Self> {
        let factory = factory()?;
        let mut fonts = None;
        // SAFETY: `fonts` is valid for the call that fills it.
        unsafe { factory.GetSystemFontCollection(&mut fonts, false)?; }
        let fonts: IDWriteFontCollection = fonts.ok_or(E_POINTER)?;
        // SAFETY: plain COM calls; the out pointers are valid for the length of each call.
        let family = |wanted: PCWSTR, else_: PCWSTR| unsafe {
            let (mut index, mut found) = (0, BOOL::default());
            fonts.FindFamilyName(wanted, &mut index, &mut found)?;
            Ok::<_, Error>(if found.as_bool() { wanted } else { else_ })
        };
        let (text, icons) = (family(w!("Segoe UI Variable Text"), w!("Segoe UI"))?, family(w!("Segoe Fluent Icons"), w!("Segoe MDL2 Assets"))?);
        let format = |s: Style| unsafe {
            let family = if s.is_icon() { icons } else { text };
            let f = factory.CreateTextFormat(family, None, s.weight(), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, s.size(), w!("vi"))?;
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, s.line(), s.baseline())?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
            Ok::<_, Error>(f)
        };
        let [a, b, c, d, e, f, g] = Style::ALL.map(format);
        Ok(Self {
            formats: [a?, b?, c?, d?, e?, f?, g?],
            recorder: Recorder.into(),
            mask: RefCell::default(),
            factory,
            layouts: RefCell::default(),
            #[cfg(test)]
            cut: RefCell::default(),
        })
    }

    /// Width and height of `s`, wrapped at `max_width`. Give infinity for its natural width.
    pub fn measure(&self, s: &str, style: Style, max_width: f32) -> (f32, f32) {
        self.lay_out(s, style, max_width, Align::Left, Overflow::Wrap).map_or((0.0, 0.0), |l| (l.w, l.h))
    }

    /// Draws `s` in `r`, centred between its top and bottom. A text DirectWrite refuses is left out.
    pub(super) fn draw(&self, t: &mut Target, s: &str, style: Style, r: Rect, align: Align, overflow: Overflow) {
        let Ok(l) = self.lay_out(s, style, r.w, align, overflow) else { return };
        // Lines of a wrapped text are aligned in their layout, which is as wide as the box.
        let x = match align { _ if l.h > style.line() => 0.0, Align::Left => 0.0, Align::Center => (r.w - l.w) / 2.0, Align::Right => r.w - l.w };
        let y = r.y + (r.h - l.h) / 2.0;
        for run in &*l.runs { let _ = self.draw_run(t, run, r.x + x + run.x, y + run.y); }
    }

    fn draw_run(&self, t: &mut Target, r: &Run, x: f32, y: f32) -> Result<()> {
        let run = DWRITE_GLYPH_RUN { fontFace: ManuallyDrop::new(Some(r.face.clone())), fontEmSize: r.size, glyphCount: r.glyphs.len() as u32, glyphIndices: r.glyphs.as_ptr(), glyphAdvances: r.widths.as_ptr(),
            glyphOffsets: r.offsets.as_ptr(), isSideways: false.into(), bidiLevel: r.bidi };
        let to_pixels = DWRITE_MATRIX { m11: t.scale, m22: t.scale, dx: x * t.scale, dy: (y * t.scale).round(), ..Default::default() };
        // SAFETY: the lists of `run` are as long as it says and outlive the call; `mask` is as large as the bounds.
        unsafe {
            let glyphs = self.factory.CreateGlyphRunAnalysis(&run, Some(&to_pixels), DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_MEASURING_MODE_NATURAL, DWRITE_GRID_FIT_MODE_DEFAULT, DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, 0.0, 0.0);
            drop(ManuallyDrop::into_inner(run.fontFace));
            let glyphs = glyphs?;
            let r = glyphs.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1)?;
            let (w, h) = ((r.right - r.left).max(0) as usize, (r.bottom - r.top).max(0) as usize);
            if w * h == 0 { return Ok(()); }
            let mut mask = self.mask.borrow_mut();
            mask.resize(w * h, 0);
            glyphs.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &r, &mut mask)?;
            blend(t, &mask, w, (r.left - t.origin.0, r.top - t.origin.1));
        }
        Ok(())
    }

    fn lay_out(&self, s: &str, style: Style, max: f32, align: Align, overflow: Overflow) -> Result<Laid> {
        let mut h = DefaultHasher::new();
        s.hash(&mut h);
        let text = h.finish();
        let natural = self.cached(Key { text, style, width: f32::INFINITY.to_bits(), align: Align::Left, overflow: Overflow::Wrap }, || self.create(&utf16(s), style, f32::INFINITY, Align::Left))?;
        if natural.w <= max + 0.01 { return Ok(natural); }
        self.cached(Key { text, style, width: max.to_bits(), align, overflow }, || match overflow {
            Overflow::Wrap => self.create(&utf16(s), style, max, align),
            _ => {
                #[cfg(test)]
                self.cut.borrow_mut().push(s.to_string());
                Ok(self.fitting(s, natural.w, style, max, overflow)?.1)
            }
        })
    }

    /// `s` with "…" in its middle where it is wider than `max`, for a part of a longer text.
    pub fn shortened(&self, s: &str, style: Style, max: f32) -> String {
        let w = self.measure(s, style, f32::INFINITY).0;
        if w <= max { return s.into(); }
        self.fitting(s, w, style, max, Overflow::Middle).map_or_else(|_| s.into(), |(short, _)| String::from_utf16_lossy(&short))
    }

    /// `s`, which is `w` wide, cut to `max`.
    fn fitting(&self, s: &str, w: f32, style: Style, max: f32, overflow: Overflow) -> Result<(Vec<u16>, Laid)> {
        let (mut room, full) = (max, self.layout(&utf16(s), style, f32::INFINITY, Align::Left)?);
        loop {
            let short = self.shorten(&utf16(s), &full, w, style, room, overflow)?;
            let l = self.create(&short, style, f32::INFINITY, Align::Left)?;
            // Kerning beside the dots can add a part of a pixel.
            if l.w <= max + 0.01 || room <= 0.0 { break Ok((short, l)); }
            room -= l.w - max + 0.1;
        }
    }

    fn cached(&self, key: Key, make: impl FnOnce() -> Result<Laid>) -> Result<Laid> {
        if let Some(l) = self.layouts.borrow().get(&key) { return Ok(l.clone()); }
        let l = make()?;
        let mut all = self.layouts.borrow_mut();
        if all.len() >= MOST_LAYOUTS { all.clear(); }
        all.insert(key, l.clone());
        Ok(l)
    }

    fn layout(&self, s: &[u16], style: Style, max: f32, align: Align) -> Result<IDWriteTextLayout> {
        // SAFETY: plain COM calls.
        unsafe {
            let layout = self.factory.CreateTextLayout(s, &self.formats[style as usize], max.clamp(0.0, 1e6), 1e6)?;
            layout.SetTextAlignment(match align { Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING, Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER, Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING })?;
            Ok(layout)
        }
    }

    fn create(&self, s: &[u16], style: Style, max: f32, align: Align) -> Result<Laid> {
        let (layout, mut m, mut runs) = (self.layout(s, style, max, align)?, DWRITE_TEXT_METRICS::default(), Vec::<Run>::new());
        // SAFETY: `m` is valid for the call that fills it; the recorder uses the context as the list it is, and only
        // during its call.
        unsafe {
            layout.GetMetrics(&mut m)?;
            layout.Draw(Some((&raw mut runs).cast_const().cast()), &self.recorder, 0.0, 0.0)?;
        }
        Ok(Laid { runs: runs.into(), w: m.width, h: m.height })
    }

    /// The part of `s` that fits into `max` together with "…". `full` is the layout of all of `s` in one line, which is
    /// `full_w` wide. Cuts only between clusters, so an accent never loses its letter.
    fn shorten(&self, s: &[u16], full: &IDWriteTextLayout, full_w: f32, style: Style, max: f32, overflow: Overflow) -> Result<Vec<u16>> {
        const DOTS: u16 = '…' as u16;
        let room = max - self.measure("…", style, f32::INFINITY).0;
        // First and last code unit of the cluster at `x`, and where it starts.
        let cluster = |x: f32| -> Result<(usize, usize, f32)> {
            let (mut a, mut b, mut m) = (BOOL::default(), BOOL::default(), DWRITE_HIT_TEST_METRICS::default());
            // SAFETY: plain COM call; all three out values live on this stack.
            unsafe { full.HitTestPoint(x, 0.0, &mut a, &mut b, &mut m)?; }
            Ok((m.textPosition as usize, (m.textPosition + m.length) as usize, m.left))
        };
        if room <= 0.0 { return Ok(vec![DOTS]); }
        let tail = if overflow == Overflow::Middle {
            let name = s.iter().rposition(|c| *c == u16::from(b'\\') || *c == u16::from(b'/')).unwrap_or(0);
            let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
            // SAFETY: as above.
            unsafe { full.HitTestTextPosition(name as u32, false, &mut x, &mut y, &mut m)?; }
            let width = if name > 0 { full_w - x } else { room / 2.0 };
            let (start, next, left) = cluster(full_w - width.clamp(room / 2.0, room))?;
            // The cluster that is only partly in would be too wide.
            if left + 0.01 < full_w - width.clamp(room / 2.0, room) { next } else { start }
        } else { s.len() };
        let tail_width = if tail < s.len() {
            let (mut x, mut y, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
            // SAFETY: as above.
            unsafe { full.HitTestTextPosition(tail as u32, false, &mut x, &mut y, &mut m)?; }
            full_w - x
        } else { 0.0 };
        let head = if room > tail_width { cluster(room - tail_width)?.0 } else { 0 };
        Ok([&s[..head], &[DOTS], &s[tail..]].concat())
    }
}

fn utf16(s: &str) -> Vec<u16> { s.encode_utf16().collect() }

/// One of our own: what the shared one has learned about fonts stays until the process ends.
fn factory() -> Result<IDWriteFactory2> {
    type Create = unsafe extern "system" fn(DWRITE_FACTORY_TYPE, *const GUID, *mut *mut c_void) -> HRESULT;
    // SAFETY: `Create` is the documented signature of DWriteCreateFactory, and `p` receives an owned interface pointer.
    unsafe {
        let dll = LoadLibraryExW(w!("dwrite.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let create = GetProcAddress(dll, s!("DWriteCreateFactory")).ok_or_else(Error::from_thread)?;
        let mut p = std::ptr::null_mut();
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Create>(create)(DWRITE_FACTORY_TYPE_ISOLATED, &IDWriteFactory2::IID, &mut p).ok()?;
        Ok(IDWriteFactory2::from_raw(p))
    }
}

/// Copies each run of glyphs of a layout into a list.
#[implement(IDWriteTextRenderer)]
struct Recorder;

impl IDWritePixelSnapping_Impl for Recorder_Impl {
    // `draw_run` rounds the baseline itself.
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> Result<BOOL> { Ok(true.into()) }
    fn GetCurrentTransform(&self, _: *const c_void, m: *mut DWRITE_MATRIX) -> Result<()> {
        // SAFETY: DirectWrite passes a valid matrix to fill.
        unsafe { *m = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() }; }
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> Result<f32> { Ok(1.0) }
}

impl IDWriteTextRenderer_Impl for Recorder_Impl {
    fn DrawGlyphRun(&self, context: *const c_void, x: f32, y: f32, _: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<'_, IUnknown>) -> Result<()> {
        /// DirectWrite may leave a list out; then every entry is 0.
        unsafe fn copy<T: Copy + Default>(from: *const T, n: usize) -> Vec<T> { if from.is_null() { vec![T::default(); n] } else { unsafe { std::slice::from_raw_parts(from, n) }.to_vec() } }
        // SAFETY: `context` is the list given to `Draw`, which nobody else touches meanwhile; `run` and its lists are valid.
        unsafe {
            let (runs, r) = (&mut *context.cast_mut().cast::<Vec<Run>>(), &*run);
            let n = r.glyphCount as usize;
            let face = (*r.fontFace).clone().ok_or(E_POINTER)?;
            runs.push(Run { face, size: r.fontEmSize, x, y, glyphs: copy(r.glyphIndices, n), widths: copy(r.glyphAdvances, n), offsets: copy(r.glyphOffsets, n), bidi: r.bidiLevel });
        }
        Ok(())
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<'_, IUnknown>) -> Result<()> { Ok(()) }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<'_, IUnknown>) -> Result<()> { Ok(()) }
    fn DrawInlineObject(&self, _: *const c_void, _: f32, _: f32, _: Ref<'_, IDWriteInlineObject>, _: BOOL, _: BOOL, _: Ref<'_, IUnknown>) -> Result<()> { Ok(()) }
}

/// Puts the colour of `t` through a mask of rows of `w` at `(x, y)`; what lies outside is cut off.
fn blend(t: &mut Target, mask: &[u8], w: usize, (x, y): (i32, i32)) {
    let (skip, from) = ((-x).max(0) as usize, x.max(0) as usize);
    let row = t.width as usize;
    if skip >= w || from >= row { return; }
    for (i, line) in mask.chunks_exact(w).enumerate() {
        let Ok(at) = usize::try_from(y + i as i32) else { continue };
        let Some(pixels) = t.buf.get_mut(at * row * 4..(at + 1) * row * 4) else { break };
        for (p, &m) in pixels.as_chunks_mut::<4>().0[from..].iter_mut().zip(&line[skip..]) {
            if m == 0 { continue; }
            let m = t.weights[m as usize];
            let keep = 255 - (t.color[3] as u32 * m as u32 + 127) / 255;
            for (p, c) in p.iter_mut().zip(t.color) { *p = ((c as u32 * m as u32 + *p as u32 * keep + 127) / 255) as u8; }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: &str = r"D:\Ảnh\Đà Lạt 2026\ảnh bìa mùa hè – bản cuối cùng gửi in.jpg";

    #[test]
    fn text_never_gets_wider_than_its_box() {
        let e = TextEngine::new().unwrap();
        for style in [Style::Caption, Style::Body, Style::Strong, Style::Title] {
            for overflow in [Overflow::Wrap, Overflow::End, Overflow::Middle] {
                for max in 20..400 {
                    let l = e.lay_out(LONG, style, max as f32, Align::Left, overflow).unwrap();
                    assert!(l.w <= max as f32 + 0.5, "{style:?} {overflow:?} {max}: {}", l.w);
                    if overflow != Overflow::Wrap { assert_eq!(l.h, style.line()); }
                }
            }
        }
    }

    #[test]
    fn a_cut_path_keeps_its_file_name_and_uses_the_room() {
        let e = TextEngine::new().unwrap();
        let short = |s: &str, max: f32, o| {
            let full = e.layout(&utf16(s), Style::Body, f32::INFINITY, Align::Left).unwrap();
            String::from_utf16(&e.shorten(&utf16(s), &full, e.measure(s, Style::Body, f32::INFINITY).0, Style::Body, max, o).unwrap()).unwrap()
        };
        let path = r"C:\Users\Thanh\Pictures\Đà Lạt\DSC_0417.png";
        let cut = short(path, 200.0, Overflow::Middle);
        assert!(cut.starts_with(r"C:\U") && cut.ends_with(r"…\DSC_0417.png"), "{cut}");
        assert!(short(path, 60.0, Overflow::Middle).ends_with(".png"));
        assert!(short("DSC_0417 bản cuối.png", 100.0, Overflow::Middle).ends_with("i.png"));
        let end = short(LONG, 200.0, Overflow::End);
        assert!(end.ends_with('…') && e.measure(&end, Style::Body, f32::INFINITY).0 > 180.0, "{end}");
        assert_eq!(short(LONG, 5.0, Overflow::End), "…");
        // A letter with separate accents is cut as a whole.
        let decomposed = "e\u{302}\u{301}".repeat(20);
        for max in 20..100 {
            let n = short(&decomposed, max as f32, Overflow::End).chars().count();
            assert_eq!(n % 3, 1, "{max}: {n}");
        }
    }

    #[test]
    fn wrapped_lines_have_the_fixed_height() {
        let e = TextEngine::new().unwrap();
        assert_eq!(e.measure("Ấ Ệ Ự", Style::Body, f32::INFINITY).1, 20.0);
        let (w, h) = e.measure(LONG, Style::Caption, 120.0);
        assert!(w <= 120.0 && h >= 48.0 && h % 16.0 == 0.0, "{w} {h}");
    }

    #[test]
    fn weights_keep_the_ends_and_never_fall() {
        for rgb in [[0; 3], [255; 3], [0x6C, 0xC5, 0xDE]] {
            let w = weights(rgb);
            assert_eq!((w[0], w[255]), (0, 255));
            assert!(w.is_sorted() && w[128] > 128, "{rgb:?}");
        }
    }

    #[test]
    fn a_mask_that_hangs_over_every_edge_is_cut_off() {
        let mut buf = [0; 3 * 2 * 4];
        let mut t = Target { buf: &mut buf, width: 3, origin: (0, 0), scale: 1.0, color: [10, 20, 30, 255], weights: weights([30, 20, 10]) };
        blend(&mut t, &[255; 6 * 5], 6, (-2, -1));
        blend(&mut t, &[255; 4], 2, (3, 0));
        blend(&mut t, &[255; 4], 2, (0, 2));
        blend(&mut t, &[255; 4], 2, (-2, 0));
        assert_eq!(buf, [10, 20, 30, 255].repeat(6)[..]);
    }
}
