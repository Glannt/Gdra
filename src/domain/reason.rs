//! Why an item failed. The history file stores the English key, optionally followed by ": detail"; v0.4.0 wrote the
//! same texts, so its lines read back as reasons and it can read ours.
use super::registry::Text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    NeedsFfmpeg, NotAudio, NoAudioStream, ConversionFailed, TookTooLong, BadOutput, Cancelled, Changed, Crashed, Internal,
    SameFolder, Blocked, NoMemory, NotScanned, WrongType, TooLarge, NotZip, UnsafeZip, ZipTooLarge, ZipTooManyEntries,
    /// Anything else, such as a message from Windows: the detail is the whole text.
    Other,
}

impl Reason {
    const ALL: [Self; 21] = [Self::NeedsFfmpeg, Self::NotAudio, Self::NoAudioStream, Self::ConversionFailed, Self::TookTooLong, Self::BadOutput,
        Self::Cancelled, Self::Changed, Self::Crashed, Self::Internal, Self::SameFolder, Self::Blocked, Self::NoMemory, Self::NotScanned, Self::WrongType, Self::TooLarge, Self::NotZip,
        Self::UnsafeZip, Self::ZipTooLarge, Self::ZipTooManyEntries, Self::Other];

    /// English and Vietnamese; the English text is also the stored key.
    pub const fn label(self) -> Text {
        match self {
            Self::NeedsFfmpeg => ("Needs FFmpeg", "Cần FFmpeg"),
            Self::NotAudio => ("Not a readable audio file", "Không đọc được tệp âm thanh"),
            Self::NoAudioStream => ("No audio stream", "Không có luồng âm thanh"),
            Self::ConversionFailed => ("Conversion failed", "Chuyển đổi thất bại"),
            Self::TookTooLong => ("Took too long", "Quá lâu, đã dừng"),
            Self::BadOutput => ("Output failed validation", "Tệp kết quả không hợp lệ"),
            Self::Cancelled => ("Cancelled", "Đã hủy"),
            Self::Changed => ("File changed or missing since it was picked", "Tệp đã đổi hoặc không còn từ lúc chọn"),
            Self::Crashed => ("Processing crashed", "Xử lý bị lỗi"),
            Self::Internal => ("Internal error", "Lỗi nội bộ"),
            Self::SameFolder => ("Already in that folder", "Đã ở trong thư mục đó"),
            Self::Blocked => ("Blocked", "Đã chặn"),
            Self::NoMemory => ("Not enough memory for this image", "Không đủ bộ nhớ cho ảnh này"),
            Self::NotScanned => ("Could not be scanned", "Không quét được"),
            Self::WrongType => ("The content does not match the file type", "Nội dung không khớp với loại tệp"),
            Self::TooLarge => ("File too large", "Tệp quá lớn"),
            Self::NotZip => ("Not a readable zip", "Không đọc được tệp zip"),
            Self::UnsafeZip => ("Unsafe path in archive", "Tệp nén chứa đường dẫn không an toàn"),
            Self::ZipTooLarge => ("Archive expands beyond 8 GB", "Tệp nén bung ra hơn 8 GB"),
            Self::ZipTooManyEntries => ("Too many entries", "Tệp nén có quá nhiều mục"),
            Self::Other => ("", ""),
        }
    }

    /// Its number in a worker's message; only the same exe reads it back.
    pub fn from_code(code: u8) -> Option<Self> { Self::ALL.into_iter().find(|r| *r as u8 == code) }

    pub const fn key(self) -> &'static str { self.label().0 }

    /// The text that is stored and that `parse` reads back.
    pub fn text(self, detail: &str) -> String {
        match (self, detail) {
            (Self::Other, d) => d.to_string(),
            (r, "") => r.key().to_string(),
            (r, d) => format!("{}: {d}", r.key()),
        }
    }

    pub fn parse(text: &str) -> (Self, &str) {
        Self::ALL.into_iter().filter(|r| *r != Self::Other)
            .find_map(|r| match text.strip_prefix(r.key())? { "" => Some((r, "")), rest => Some((r, rest.strip_prefix(": ")?)) })
            .unwrap_or((Self::Other, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_reads_back() {
        for r in Reason::ALL {
            for detail in ["", "a.png: odd; more"] { assert_eq!(Reason::parse(&r.text(detail)), (r, detail), "{r:?}"); }
        }
    }

    #[test]
    fn unknown_texts_stay_whole() {
        assert_eq!(Reason::parse("Access is denied. (os error 5)"), (Reason::Other, "Access is denied. (os error 5)"));
        assert_eq!(Reason::parse("Cancelled by policy"), (Reason::Other, "Cancelled by policy"), "a key is a whole word");
    }
}
