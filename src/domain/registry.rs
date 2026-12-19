//! Operation registry (SPEC §6.2, §9): the only place that decides what the wheel may offer.
use super::context::{FileContext, FileKind};
use crate::{media::audio::AudioFormat, models::conversion::OutputFormat};

/// Message when an audio job finds no FFmpeg; the UI turns it into the download offer.
pub const NEEDS_FFMPEG: &str = "Needs FFmpeg";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode { Convert, Tools, Actions }

impl Mode {
    pub fn next(self) -> Self { match self { Self::Convert => Self::Tools, Self::Tools => Self::Actions, Self::Actions => Self::Convert } }
    pub fn label(self) -> (&'static str, &'static str) {
        match self { Self::Convert => ("Convert", "Chuyển đổi"), Self::Tools => ("Tools", "Công cụ"), Self::Actions => ("Actions", "Thao tác") }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Batch { PerFile, Aggregate, SingleOnly }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Convert(OutputFormat),
    /// Clockwise degrees: 90, 180 or 270.
    Rotate(u16),
    /// true = mirror left/right.
    Flip(bool),
    Grayscale,
    /// Re-encode in the same format at this quality.
    Compress(u8),
    /// Re-encode in the same format without EXIF/XMP/text chunks (S11 "remove metadata").
    StripMetadata,
    Reveal, CopyPath, CopyName, Terminal, CopyTo, MoveTo, Zip,
    /// .zip into a new folder next to it.
    Extract,
    /// Image editor (S04): the wheel opens the editor; the job carries the chosen parameters.
    Edit(EditParams),
    /// Opens the File information window (S11); writes nothing.
    Info,
    /// Audio file to MP3/WAV through FFmpeg.
    Audio(AudioFormat),
}

/// Settings from the image editor, applied in this order: resize, rotate, flip, grayscale, encode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditParams {
    /// Percent of the original size, 1–400 (100 = unchanged). Ignored when `max_side` is set.
    pub scale_pct: u16,
    /// Fit inside this many pixels on the longer side (0 = off). Never enlarges.
    pub max_side: u32,
    /// Clockwise: 0, 90, 180 or 270.
    pub rotate: u16,
    pub flip_h: bool,
    pub flip_v: bool,
    pub gray: bool,
    /// `Same` keeps each file's format.
    pub format: OutputFormat,
    pub quality: u8,
}

impl Default for EditParams {
    fn default() -> Self { Self { scale_pct: 100, max_side: 0, rotate: 0, flip_h: false, flip_v: false, gray: false, format: OutputFormat::Same, quality: 90 } }
}

impl EditParams {
    /// Rejects values the editor UI should never produce (EDIT_INVALID_PARAMS).
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(1..=400).contains(&self.scale_pct) { return Err("Scale must be 1–400 %"); }
        if self.max_side > 30_000 { return Err("Longest side must be at most 30000 px"); }
        if ![0, 90, 180, 270].contains(&self.rotate) { return Err("Rotation must be 0, 90, 180 or 270"); }
        if !(1..=100).contains(&self.quality) { return Err("Quality must be 1–100"); }
        Ok(())
    }
    pub fn is_noop(&self) -> bool { *self == Self { quality: self.quality, ..Self::default() } }
}

#[derive(Debug, Clone, Copy)]
pub struct Descriptor {
    pub id: &'static str,
    pub mode: Mode,
    /// Submenu this item sits in (en, vi); None = on the root ring.
    pub group: Option<(&'static str, &'static str)>,
    pub label: (&'static str, &'static str),
    /// Kinds every input must have; empty = any file or folder.
    pub inputs: &'static [FileKind],
    pub batch: Batch,
    pub op: Op,
}

const IMG: &[FileKind] = &[FileKind::Image];
const AUD: &[FileKind] = &[FileKind::Audio];

pub fn all() -> Vec<Descriptor> {
    let d = |id, mode, group, label, inputs, batch, op| Descriptor { id, mode, group, label, inputs, batch, op };
    let mut v = Vec::new();
    use OutputFormat as F;
    for (f, id, more) in [(F::Png, "convert.image.png", false), (F::Jpeg, "convert.image.jpg", false), (F::WebP, "convert.image.webp", false),
        (F::Avif, "convert.image.avif", false), (F::Bmp, "convert.image.bmp", true), (F::Tiff, "convert.image.tiff", true),
        (F::Gif, "convert.image.gif", true), (F::Ico, "convert.image.ico", true), (F::Tga, "convert.image.tga", true), (F::Qoi, "convert.image.qoi", true)] {
        v.push(d(id, Mode::Convert, more.then_some(("More", "Khác")), (f.label(), f.label()), IMG, Batch::PerFile, Op::Convert(f)));
    }
    for (f, id) in [(AudioFormat::Mp3, "convert.audio.mp3"), (AudioFormat::Wav, "convert.audio.wav")] {
        v.push(d(id, Mode::Convert, None, (f.label(), f.label()), AUD, Batch::PerFile, Op::Audio(f)));
    }
    let rot = Some(("Rotate", "Xoay"));
    v.push(d("tool.image.rotate.90", Mode::Tools, rot, ("90° right", "Phải 90°"), IMG, Batch::PerFile, Op::Rotate(90)));
    v.push(d("tool.image.rotate.180", Mode::Tools, rot, ("180°", "180°"), IMG, Batch::PerFile, Op::Rotate(180)));
    v.push(d("tool.image.rotate.270", Mode::Tools, rot, ("90° left", "Trái 90°"), IMG, Batch::PerFile, Op::Rotate(270)));
    let flip = Some(("Flip", "Lật"));
    v.push(d("tool.image.flip.h", Mode::Tools, flip, ("Horizontal", "Ngang"), IMG, Batch::PerFile, Op::Flip(true)));
    v.push(d("tool.image.flip.v", Mode::Tools, flip, ("Vertical", "Dọc"), IMG, Batch::PerFile, Op::Flip(false)));
    v.push(d("tool.image.edit", Mode::Tools, None, ("Edit…", "Chỉnh sửa…"), IMG, Batch::PerFile, Op::Edit(EditParams::default())));
    v.push(d("tool.image.grayscale", Mode::Tools, None, ("Grayscale", "Ảnh xám"), IMG, Batch::PerFile, Op::Grayscale));
    v.push(d("tool.image.strip_metadata", Mode::Tools, None, ("Remove metadata", "Xoá metadata"), IMG, Batch::PerFile, Op::StripMetadata));
    let comp = Some(("Compress", "Nén"));
    v.push(d("tool.image.compress.high", Mode::Tools, comp, ("High quality", "Chất lượng cao"), IMG, Batch::PerFile, Op::Compress(85)));
    v.push(d("tool.image.compress.medium", Mode::Tools, comp, ("Balanced", "Cân bằng"), IMG, Batch::PerFile, Op::Compress(70)));
    v.push(d("tool.image.compress.small", Mode::Tools, comp, ("Smallest", "Nhỏ nhất"), IMG, Batch::PerFile, Op::Compress(50)));
    v.push(d("action.reveal", Mode::Actions, None, ("Show in folder", "Hiện trong thư mục"), &[], Batch::SingleOnly, Op::Reveal));
    let copy = Some(("Copy", "Copy"));
    v.push(d("action.copy_path", Mode::Actions, copy, ("Copy path", "Copy đường dẫn"), &[], Batch::PerFile, Op::CopyPath));
    v.push(d("action.copy_name", Mode::Actions, copy, ("Copy name", "Copy tên"), &[], Batch::PerFile, Op::CopyName));
    v.push(d("action.open_terminal", Mode::Actions, None, ("Terminal here", "Mở terminal"), &[], Batch::SingleOnly, Op::Terminal));
    v.push(d("action.copy_to", Mode::Actions, None, ("Copy to…", "Copy tới…"), &[], Batch::PerFile, Op::CopyTo));
    v.push(d("action.move_to", Mode::Actions, None, ("Move to…", "Chuyển tới…"), &[], Batch::PerFile, Op::MoveTo));
    v.push(d("action.zip", Mode::Actions, None, ("Zip", "Nén zip"), &[], Batch::Aggregate, Op::Zip));
    v.push(d("action.extract", Mode::Actions, None, ("Extract here", "Giải nén"), &[FileKind::Archive], Batch::PerFile, Op::Extract));
    v.push(d("action.info", Mode::Actions, None, ("File info", "Thông tin file"), &[], Batch::SingleOnly, Op::Info));
    v
}

/// Ok, or why the operation is not offered (shown for diagnostics, never as a dead button).
pub fn can_apply(d: &Descriptor, ctx: &FileContext) -> Result<(), &'static str> {
    if ctx.is_empty() { return Err("No files"); }
    if d.batch == Batch::SingleOnly && ctx.items.len() != 1 { return Err("Works on one item only"); }
    if !d.inputs.is_empty() && !ctx.items.iter().all(|i| d.inputs.contains(&i.kind)) { return Err("Not available for this file type"); }
    // shortcut: only .zip is read (zip crate); 7z/rar/tar need another provider, add when one is chosen.
    if d.op == Op::Extract && !ctx.items.iter().all(|i| i.path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))) {
        return Err("Only .zip archives");
    }
    if let Op::Convert(f) = d.op && ctx.items.iter().all(|i| OutputFormat::of_path(&i.path) == f) {
        return Err("Already in this format"); // SPEC §S03: no source = target no-op
    }
    if let Op::Audio(f) = d.op && ctx.items.iter().all(|i| AudioFormat::of_path(&i.path) == Some(f)) {
        return Err("Already in this format");
    }
    Ok(())
}

/// Operations offered in `mode` for this context, in registry order.
pub fn available(mode: Mode, ctx: &FileContext) -> Vec<Descriptor> {
    all().into_iter().filter(|d| d.mode == mode && can_apply(d, ctx).is_ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique() {
        let ids: Vec<_> = all().iter().map(|d| d.id).collect();
        assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
    }

    fn ctx(kind: FileKind, name: &str) -> FileContext {
        use crate::domain::context::Item;
        FileContext { items: vec![Item { path: name.into(), name: name.into(), kind }] }
    }

    #[test]
    fn audio_items_for_audio_only() {
        let ids = |c: &FileContext| available(Mode::Convert, c).iter().map(|d| d.id).collect::<Vec<_>>();
        assert_eq!(ids(&ctx(FileKind::Audio, "song.flac")), ["convert.audio.mp3", "convert.audio.wav"]);
        assert!(ids(&ctx(FileKind::Image, "a.png")).iter().all(|i| !i.contains("audio")));
        assert!(ids(&ctx(FileKind::Audio, "song.flac")).iter().all(|i| !i.contains("image")));
    }

    #[test]
    fn mp3_to_mp3_not_offered() {
        let d = all().into_iter().find(|d| d.id == "convert.audio.mp3").unwrap();
        assert_eq!(can_apply(&d, &ctx(FileKind::Audio, "song.mp3")), Err("Already in this format"));
    }
}

/// Name suffix for tool outputs (en, vi); conversions keep the name and change the extension.
pub fn suffix(op: Op) -> (&'static str, &'static str) {
    match op {
        Op::Rotate(_) => ("rotated", "xoay"),
        Op::Flip(_) => ("flipped", "lật"),
        Op::Grayscale => ("gray", "xám"),
        Op::Compress(_) => ("compressed", "nén"),
        Op::StripMetadata => ("clean", "sạch"),
        Op::Edit(_) => ("edited", "sửa"),
        _ => ("", ""),
    }
}
