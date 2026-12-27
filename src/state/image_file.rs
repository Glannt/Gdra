//! One row of the image queue.
use crate::{domain::conversion::is_supported_image, security::ScanReport};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStatus {
    Queued,
    Processing,
    Completed,
    Failed(String),
    Skipped(String),
}

#[derive(Debug, Clone)]
pub struct ImageFile {
    pub path: PathBuf,
    pub name: String,
    pub size_bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub format: String,
    pub output_size: Option<u64>,
    pub output_path: Option<PathBuf>,
    pub status: FileStatus,
    /// Threat scan result; None when auto-scan is off.
    pub scan: Option<ScanReport>,
}

impl ImageFile {
    pub fn from_path(path: PathBuf) -> Option<Self> {
        if !is_supported_image(&path) { return None; }
        let metadata = std::fs::metadata(&path).ok()?;
        let name = path.file_name()?.to_string_lossy().into_owned();
        let format = path.extension()?.to_string_lossy().to_ascii_uppercase();
        Some(Self {
            path, name, size_bytes: metadata.len(), width: None, height: None,
            format, output_size: None, output_path: None, status: FileStatus::Queued, scan: None,
        })
    }
}
