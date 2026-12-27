//! FileContext (SPEC §6.1): a snapshot of what the user picked. Each file's kind comes from its first 64 bytes
//! (`capability::detect`), so the wheel offers what the file really is, not what its name says.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind { Image, Pdf, Archive, Video, Audio, Document, Folder, Other }

impl FileKind {
    pub const ALL: [Self; 8] = [Self::Image, Self::Pdf, Self::Archive, Self::Video, Self::Audio, Self::Document, Self::Folder, Self::Other];
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item { pub path: PathBuf, pub name: String, pub kind: FileKind }

impl Item {
    /// Still there and still what it was when it was picked.
    pub fn is_current(&self) -> bool {
        if self.kind == FileKind::Folder { self.path.is_dir() } else { self.path.is_file() && super::capability::detect(&self.path) == self.kind }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileContext { pub items: Vec<Item> }

impl FileContext {
    /// Paths that no longer exist are dropped; the caller sees the count shrink.
    pub fn new(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        let items = paths.into_iter().filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            let name = path.file_name()?.to_string_lossy().into_owned();
            let kind = if meta.is_dir() { FileKind::Folder } else { super::capability::detect(&path) };
            Some(Item { path, name, kind })
        }).collect();
        Self { items }
    }

    pub fn is_empty(&self) -> bool { self.items.is_empty() }

}

/// Kind from the name alone (no file access), for paths that may not exist yet.
pub fn kind_of(path: &Path) -> FileKind { super::capability::by_extension(path) }
