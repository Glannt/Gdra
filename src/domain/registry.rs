//! Operation registry (SPEC §6.2, §9): the only place that decides what the wheel may offer.
use super::{context::{FileContext, FileKind}, conversion::OutputFormat};
use crate::media::audio::AudioFormat;

/// A text for the user: English, Vietnamese.
pub type Text = (&'static str, &'static str);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode { Convert, Tools, Actions }

impl Op {
    /// Moves bytes around without looking at them; takes as long as the disk needs.
    pub fn is_file_action(self) -> bool { matches!(self, Self::CopyTo | Self::MoveTo | Self::Zip | Self::Extract) }
}

impl Mode {
    pub fn next(self) -> Self { match self { Self::Convert => Self::Tools, Self::Tools => Self::Actions, Self::Actions => Self::Convert } }
    pub fn label(self) -> Text {
        match self { Self::Convert => ("Convert", "Chuyển đổi"), Self::Tools => ("Tools", "Công cụ"), Self::Actions => ("Actions", "Thao tác tệp") }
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

impl Default for EditParams { fn default() -> Self { Self::NONE } }

impl EditParams {
    /// Changes nothing.
    pub const NONE: Self = Self { scale_pct: 100, max_side: 0, rotate: 0, flip_h: false, flip_v: false, gray: false, format: OutputFormat::Same, quality: 90 };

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

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Descriptor {
    pub id: &'static str,
    pub mode: Mode,
    /// Submenu this item sits in (en, vi); None = on the root ring.
    pub group: Option<Text>,
    pub label: Text,
    /// Kinds every input must have; empty = any file or folder.
    pub inputs: &'static [FileKind],
    pub batch: Batch,
    pub op: Op,
}

const IMG: &[FileKind] = &[FileKind::Image];
const AUD: &[FileKind] = &[FileKind::Audio];

const MORE: Text = ("More", "Khác");
const ROTATE: Text = ("Rotate", "Xoay");
const FLIP: Text = ("Flip", "Lật");
const COMPRESS: Text = ("Compress", "Nén ảnh");
const COPY: Text = ("Copy as text", "Chép dạng chữ");

// The order in a table is the order in the wheel. Ids are stored (history, hidden items), so they never change.
pub static IMAGE_OPS: &[Descriptor] = &[
    Descriptor { id: "convert.image.png", mode: Mode::Convert, group: None, label: ("PNG", "PNG"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::Png) },
    Descriptor { id: "convert.image.jpg", mode: Mode::Convert, group: None, label: ("JPG", "JPG"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::Jpeg) },
    Descriptor { id: "convert.image.webp", mode: Mode::Convert, group: None, label: ("WebP", "WebP"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::WebP) },
    Descriptor { id: "convert.image.avif", mode: Mode::Convert, group: None, label: ("AVIF", "AVIF"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::Avif) },
    Descriptor { id: "convert.image.bmp", mode: Mode::Convert, group: Some(MORE), label: ("BMP", "BMP"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::Bmp) },
    Descriptor { id: "convert.image.tiff", mode: Mode::Convert, group: Some(MORE), label: ("TIFF", "TIFF"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::Tiff) },
    Descriptor { id: "convert.image.gif", mode: Mode::Convert, group: Some(MORE), label: ("GIF", "GIF"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::Gif) },
    Descriptor { id: "convert.image.ico", mode: Mode::Convert, group: Some(MORE), label: ("ICO", "ICO"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::Ico) },
    Descriptor { id: "convert.image.tga", mode: Mode::Convert, group: Some(MORE), label: ("TGA", "TGA"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::Tga) },
    Descriptor { id: "convert.image.qoi", mode: Mode::Convert, group: Some(MORE), label: ("QOI", "QOI"), inputs: IMG, batch: Batch::PerFile, op: Op::Convert(OutputFormat::Qoi) },
    Descriptor { id: "tool.image.rotate.90", mode: Mode::Tools, group: Some(ROTATE), label: ("90° right", "Phải 90°"), inputs: IMG, batch: Batch::PerFile, op: Op::Rotate(90) },
    Descriptor { id: "tool.image.rotate.180", mode: Mode::Tools, group: Some(ROTATE), label: ("180°", "180°"), inputs: IMG, batch: Batch::PerFile, op: Op::Rotate(180) },
    Descriptor { id: "tool.image.rotate.270", mode: Mode::Tools, group: Some(ROTATE), label: ("90° left", "Trái 90°"), inputs: IMG, batch: Batch::PerFile, op: Op::Rotate(270) },
    Descriptor { id: "tool.image.flip.h", mode: Mode::Tools, group: Some(FLIP), label: ("Horizontal", "Ngang"), inputs: IMG, batch: Batch::PerFile, op: Op::Flip(true) },
    Descriptor { id: "tool.image.flip.v", mode: Mode::Tools, group: Some(FLIP), label: ("Vertical", "Dọc"), inputs: IMG, batch: Batch::PerFile, op: Op::Flip(false) },
    Descriptor { id: "tool.image.edit", mode: Mode::Tools, group: None, label: ("Edit…", "Chỉnh sửa…"), inputs: IMG, batch: Batch::PerFile, op: Op::Edit(EditParams::NONE) },
    Descriptor { id: "tool.image.grayscale", mode: Mode::Tools, group: None, label: ("Grayscale", "Ảnh xám"), inputs: IMG, batch: Batch::PerFile, op: Op::Grayscale },
    Descriptor { id: "tool.image.strip_metadata", mode: Mode::Tools, group: None, label: ("Remove metadata", "Xóa metadata"), inputs: IMG, batch: Batch::PerFile, op: Op::StripMetadata },
    Descriptor { id: "tool.image.compress.high", mode: Mode::Tools, group: Some(COMPRESS), label: ("High quality", "Chất lượng cao"), inputs: IMG, batch: Batch::PerFile, op: Op::Compress(85) },
    Descriptor { id: "tool.image.compress.medium", mode: Mode::Tools, group: Some(COMPRESS), label: ("Balanced", "Cân bằng"), inputs: IMG, batch: Batch::PerFile, op: Op::Compress(70) },
    Descriptor { id: "tool.image.compress.small", mode: Mode::Tools, group: Some(COMPRESS), label: ("Smallest", "Nhỏ nhất"), inputs: IMG, batch: Batch::PerFile, op: Op::Compress(50) },
];
pub static AUDIO_OPS: &[Descriptor] = &[
    Descriptor { id: "convert.audio.mp3", mode: Mode::Convert, group: None, label: ("MP3", "MP3"), inputs: AUD, batch: Batch::PerFile, op: Op::Audio(AudioFormat::Mp3) },
    Descriptor { id: "convert.audio.wav", mode: Mode::Convert, group: None, label: ("WAV", "WAV"), inputs: AUD, batch: Batch::PerFile, op: Op::Audio(AudioFormat::Wav) },
];
pub static FILE_OPS: &[Descriptor] = &[
    Descriptor { id: "action.reveal", mode: Mode::Actions, group: None, label: ("Show in folder", "Mở thư mục"), inputs: &[], batch: Batch::SingleOnly, op: Op::Reveal },
    Descriptor { id: "action.copy_path", mode: Mode::Actions, group: Some(COPY), label: ("Path", "Đường dẫn"), inputs: &[], batch: Batch::PerFile, op: Op::CopyPath },
    Descriptor { id: "action.copy_name", mode: Mode::Actions, group: Some(COPY), label: ("Name", "Tên"), inputs: &[], batch: Batch::PerFile, op: Op::CopyName },
    Descriptor { id: "action.open_terminal", mode: Mode::Actions, group: None, label: ("Terminal here", "Mở terminal"), inputs: &[], batch: Batch::SingleOnly, op: Op::Terminal },
    Descriptor { id: "action.copy_to", mode: Mode::Actions, group: None, label: ("Copy to…", "Sao chép tới…"), inputs: &[], batch: Batch::PerFile, op: Op::CopyTo },
    Descriptor { id: "action.move_to", mode: Mode::Actions, group: None, label: ("Move to…", "Di chuyển tới…"), inputs: &[], batch: Batch::PerFile, op: Op::MoveTo },
    Descriptor { id: "action.zip", mode: Mode::Actions, group: None, label: ("Compress to ZIP", "Nén thành ZIP"), inputs: &[], batch: Batch::Aggregate, op: Op::Zip },
    Descriptor { id: "action.extract", mode: Mode::Actions, group: None, label: ("Extract here", "Giải nén tại đây"), inputs: &[FileKind::Archive], batch: Batch::PerFile, op: Op::Extract },
    Descriptor { id: "action.info", mode: Mode::Actions, group: None, label: ("File info", "Thông tin tệp"), inputs: &[], batch: Batch::SingleOnly, op: Op::Info },
];

/// Every operation of every module.
pub fn all() -> impl Iterator<Item = Descriptor> { super::modules::ops(|_| true) }

/// The stored name of an operation, whatever its parameters.
pub fn id_of(op: Op) -> &'static str {
    all().find(|d| d.op == op || matches!((d.op, op), (Op::Edit(_), Op::Edit(_)))).map_or("", |d| d.id)
}

/// What `can_apply` says when every file already is what it would become.
pub const SAME_FORMAT: &str = "Already in this format";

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
        return Err(SAME_FORMAT); // SPEC §S03: no source = target no-op
    }
    if let Op::Audio(f) = d.op && ctx.items.iter().all(|i| AudioFormat::of_path(&i.path) == Some(f)) {
        return Err(SAME_FORMAT);
    }
    Ok(())
}

/// Those of `ops` that are offered in `mode` for this context, in their order.
pub fn available(ops: impl Iterator<Item = Descriptor>, mode: Mode, ctx: &FileContext) -> Vec<Descriptor> {
    ops.filter(|d| d.mode == mode && can_apply(d, ctx).is_ok()).collect()
}

/// Name suffix for tool outputs (en, vi); conversions keep the name and change the extension.
pub fn suffix(op: Op) -> Text {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique() {
        let ids: Vec<_> = all().map(|d| d.id).collect();
        assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
    }

    fn ctx(kind: FileKind, name: &str) -> FileContext {
        use crate::domain::context::Item;
        FileContext { items: vec![Item { path: name.into(), name: name.into(), kind }] }
    }

    #[test]
    fn audio_items_for_audio_only() {
        let ids = |c: &FileContext| available(all(), Mode::Convert, c).iter().map(|d| d.id).collect::<Vec<_>>();
        assert_eq!(ids(&ctx(FileKind::Audio, "song.flac")), ["convert.audio.mp3", "convert.audio.wav"]);
        assert!(ids(&ctx(FileKind::Image, "a.png")).iter().all(|i| !i.contains("audio")));
        assert!(ids(&ctx(FileKind::Audio, "song.flac")).iter().all(|i| !i.contains("image")));
    }

    #[test]
    fn mp3_to_mp3_not_offered() {
        let d = all().find(|d| d.id == "convert.audio.mp3").unwrap();
        assert_eq!(can_apply(&d, &ctx(FileKind::Audio, "song.mp3")), Err("Already in this format"));
    }
}
