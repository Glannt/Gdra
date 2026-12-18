//! Operation registry (SPEC §6.2, §9): the only place that decides what the wheel may offer.
use super::context::{FileContext, FileKind};
use crate::models::conversion::OutputFormat;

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
    /// Opens the File information window (S11); writes nothing.
    Info,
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

pub fn all() -> Vec<Descriptor> {
    let d = |id, mode, group, label, inputs, batch, op| Descriptor { id, mode, group, label, inputs, batch, op };
    let mut v = Vec::new();
    use OutputFormat as F;
    for (f, id, more) in [(F::Png, "convert.image.png", false), (F::Jpeg, "convert.image.jpg", false), (F::WebP, "convert.image.webp", false),
        (F::Avif, "convert.image.avif", false), (F::Bmp, "convert.image.bmp", true), (F::Tiff, "convert.image.tiff", true),
        (F::Gif, "convert.image.gif", true), (F::Ico, "convert.image.ico", true), (F::Tga, "convert.image.tga", true), (F::Qoi, "convert.image.qoi", true)] {
        v.push(d(id, Mode::Convert, more.then_some(("More", "Khác")), (f.label(), f.label()), IMG, Batch::PerFile, Op::Convert(f)));
    }
    let rot = Some(("Rotate", "Xoay"));
    v.push(d("tool.image.rotate.90", Mode::Tools, rot, ("90° right", "Phải 90°"), IMG, Batch::PerFile, Op::Rotate(90)));
    v.push(d("tool.image.rotate.180", Mode::Tools, rot, ("180°", "180°"), IMG, Batch::PerFile, Op::Rotate(180)));
    v.push(d("tool.image.rotate.270", Mode::Tools, rot, ("90° left", "Trái 90°"), IMG, Batch::PerFile, Op::Rotate(270)));
    let flip = Some(("Flip", "Lật"));
    v.push(d("tool.image.flip.h", Mode::Tools, flip, ("Horizontal", "Ngang"), IMG, Batch::PerFile, Op::Flip(true)));
    v.push(d("tool.image.flip.v", Mode::Tools, flip, ("Vertical", "Dọc"), IMG, Batch::PerFile, Op::Flip(false)));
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
}

/// Name suffix for tool outputs (en, vi); conversions keep the name and change the extension.
pub fn suffix(op: Op) -> (&'static str, &'static str) {
    match op {
        Op::Rotate(_) => ("rotated", "xoay"),
        Op::Flip(_) => ("flipped", "lật"),
        Op::Grayscale => ("gray", "xám"),
        Op::Compress(_) => ("compressed", "nén"),
        Op::StripMetadata => ("clean", "sạch"),
        _ => ("", ""),
    }
}
