//! FileContext (SPEC §6.1): a snapshot of what the user picked. Built from metadata and the extension only;
//! file content is never read here (the wheel must open fast).
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind { Image, Pdf, Archive, Video, Audio, Document, Folder, Other }

#[derive(Debug, Clone)]
pub struct Item { pub path: PathBuf, pub name: String, pub kind: FileKind }

#[derive(Debug, Clone)]
pub struct FileContext { pub items: Vec<Item> }

impl FileContext {
    /// Paths that no longer exist are dropped; the caller sees the count shrink.
    pub fn new(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let items = paths.into_iter().filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            let name = path.file_name()?.to_string_lossy().into_owned();
            let kind = if meta.is_dir() { FileKind::Folder } else { kind_of(&path) };
            Some(Item { path, name, kind })
        }).collect();
        Self { items }
    }

    pub fn is_empty(&self) -> bool { self.items.is_empty() }

}

pub fn kind_of(path: &Path) -> FileKind {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        _ if crate::models::image_file::is_supported_image(path) => FileKind::Image,
        "pdf" => FileKind::Pdf,
        "zip" | "tar" | "gz" | "tgz" | "7z" | "rar" => FileKind::Archive,
        "mp4" | "mkv" | "wmv" | "mov" | "avi" | "webm" => FileKind::Video,
        "mp3" | "m4a" | "wav" | "wma" | "flac" | "ogg" | "opus" => FileKind::Audio,
        "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "txt" | "rtf" => FileKind::Document,
        _ => FileKind::Other,
    }
}
