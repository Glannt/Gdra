//! Image and audio formats, and the settings of one image conversion.
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFormat { Same, Jpeg, Png, WebP, Avif, Bmp, Tiff, Gif, Ico, Tga, Qoi }
impl OutputFormat {
    /// Every format the converter can write (`Same` excluded).
    pub const ALL: [Self; 10] = [Self::Jpeg, Self::Png, Self::WebP, Self::Avif, Self::Bmp, Self::Tiff, Self::Gif, Self::Ico, Self::Tga, Self::Qoi];
    pub fn extension(self) -> &'static str {
        match self { Self::Same => "", Self::Jpeg => "jpg", Self::Png => "png", Self::WebP => "webp", Self::Avif => "avif", Self::Bmp => "bmp",
            Self::Tiff => "tiff", Self::Gif => "gif", Self::Ico => "ico", Self::Tga => "tga", Self::Qoi => "qoi" }
    }
    pub fn label(self) -> &'static str {
        match self { Self::Same => "=", Self::Jpeg => "JPG", Self::Png => "PNG", Self::WebP => "WebP", Self::Avif => "AVIF", Self::Bmp => "BMP",
            Self::Tiff => "TIFF", Self::Gif => "GIF", Self::Ico => "ICO", Self::Tga => "TGA", Self::Qoi => "QOI" }
    }
    /// The longest side that a file of this format can have. The others hold more than the scanner lets through; an ICO is
    /// made smaller anyway.
    pub fn max_side(self) -> u32 { match self { Self::WebP => 16_383, Self::Jpeg | Self::Avif | Self::Gif | Self::Tga => 65_535, _ => u32::MAX } }
    /// Formats where the quality setting changes the output.
    pub fn lossy(self) -> bool { matches!(self, Self::Jpeg | Self::WebP | Self::Avif) }
    /// Format of an input file by extension (what `Same` resolves to); unknown falls back to PNG.
    pub fn of_path(path: &std::path::Path) -> Self {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        match ext.as_str() { "jpg" | "jpeg" => Self::Jpeg, "tif" => Self::Tiff, e => Self::ALL.into_iter().find(|f| f.extension() == e).unwrap_or(Self::Png) }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat { Mp3, Wav }

impl AudioFormat {
    pub fn ext(self) -> &'static str { match self { Self::Mp3 => "mp3", Self::Wav => "wav" } }
    pub fn of_path(p: &Path) -> Option<Self> {
        match p.extension()?.to_str()?.to_ascii_lowercase().as_str() { "mp3" => Some(Self::Mp3), "wav" => Some(Self::Wav), _ => None }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConversionSettings {
    pub format: OutputFormat,
    pub quality: u8,
    pub avif_speed: u8,
    pub output_dir: Option<PathBuf>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub compression: Compression,
}

impl ConversionSettings {
    /// Where the result of `input` goes: the chosen folder, or `converted` next to it.
    pub fn folder(&self, input: &Path) -> PathBuf {
        self.output_dir.clone().unwrap_or_else(|| input.with_file_name("converted"))
    }
}

impl Default for ConversionSettings {
    fn default() -> Self {
        Self { format: OutputFormat::Same, quality: 85, avif_speed: 6,
            output_dir: None, max_width: None, max_height: None, compression: Compression::Balanced }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compression {
    /// Encode once at the chosen quality (fast).
    Balanced,
    /// Slowest encoder effort; WebP also tries lossless and keeps the smaller file.
    Smallest,
    /// Highest quality whose output fits in this many KB (quality 1 if none fits).
    TargetKb(u32),
}

impl Compression {
    /// As stored in settings and presets: `b`, `s`, or a size in KB.
    pub fn code(self) -> String { match self { Self::Balanced => "b".into(), Self::Smallest => "s".into(), Self::TargetKb(kb) => kb.to_string() } }
    pub fn from_code(code: &str) -> Option<Self> {
        match code { "b" => Some(Self::Balanced), "s" => Some(Self::Smallest), kb => kb.parse().ok().filter(|k| *k >= 5).map(Self::TargetKb) }
    }
}

/// Extensions of the images Gdra opens.
pub const SUPPORTED_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "avif", "bmp", "tif", "tiff", "gif", "ico", "tga", "qoi", "svg"];

pub fn is_supported_image(path: &std::path::Path) -> bool {
    path.extension().and_then(|v| v.to_str())
        .is_some_and(|v| SUPPORTED_EXTENSIONS.contains(&v.to_ascii_lowercase().as_str()))
}
