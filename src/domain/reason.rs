//! Why an item failed. The history file stores the English key, optionally followed by ": detail"; v0.4.0 wrote the
//! same texts, so its lines read back as reasons and it can read ours. The detail may be the words of Windows or of a
//! library: it is for the history file, windows show only what `ui::notice::reason` lets through.
use super::registry::Text;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    NeedsFfmpeg, NotAudio, NoAudioStream, ConversionFailed, TookTooLong, BadOutput, Cancelled, Changed, Crashed, Internal,
    SameFolder, Blocked, NoMemory, NotScanned, WrongType, TooLarge, NotZip, UnsafeZip, ZipTooLarge, ZipTooManyEntries,
    Damaged, InUse, NoAccess, NotFound, DiskFull, NoAnswer, FolderToOtherDrive,
    NameTaken, NoFreeName, FolderIsFile, NameTooLong, ZipSameName, ZipPassword, TooLargeForFormat, Gone,
    /// An error of Windows that has no words of its own here; the detail ends with its number.
    Windows,
}

impl Reason {
    const ALL: [Self; 36] = [Self::NeedsFfmpeg, Self::NotAudio, Self::NoAudioStream, Self::ConversionFailed, Self::TookTooLong, Self::BadOutput,
        Self::Cancelled, Self::Changed, Self::Crashed, Self::Internal, Self::SameFolder, Self::Blocked, Self::NoMemory, Self::NotScanned, Self::WrongType, Self::TooLarge, Self::NotZip,
        Self::UnsafeZip, Self::ZipTooLarge, Self::ZipTooManyEntries, Self::Damaged,
        Self::InUse, Self::NoAccess, Self::NotFound, Self::DiskFull, Self::NoAnswer, Self::FolderToOtherDrive,
        Self::NameTaken, Self::NoFreeName, Self::FolderIsFile, Self::NameTooLong, Self::ZipSameName, Self::ZipPassword, Self::TooLargeForFormat, Self::Gone, Self::Windows];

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
            Self::Damaged => ("Damaged or unsupported image", "Ảnh hỏng hoặc không được hỗ trợ"),
            Self::InUse => ("In use by another program", "Đang được chương trình khác dùng"),
            Self::NoAccess => ("No permission to read or write there", "Không có quyền đọc hoặc ghi ở đó"),
            Self::NotFound => ("File or folder not found", "Không tìm thấy tệp hoặc thư mục"),
            Self::DiskFull => ("Not enough disk space", "Không đủ dung lượng đĩa"),
            Self::NoAnswer => ("The drive or network folder does not answer", "Ổ đĩa hoặc thư mục mạng không phản hồi"),
            Self::FolderToOtherDrive => ("A folder cannot be moved to another drive. Use Copy to.", "Không thể di chuyển thư mục sang ổ đĩa khác. Hãy dùng Sao chép tới."),
            Self::NameTaken => ("A file with this name is already there", "Đã có tệp trùng tên ở đó"),
            Self::NoFreeName => ("All names for the result are taken", "Mọi tên cho tệp kết quả đều đã được dùng"),
            Self::FolderIsFile => ("A file has the name of the output folder", "Có tệp trùng tên với thư mục kết quả"),
            Self::NameTooLong => ("The name or path of the result is too long", "Tên hoặc đường dẫn kết quả quá dài"),
            Self::ZipSameName => ("The same name twice in the zip", "Tệp zip có hai mục trùng tên"),
            Self::ZipPassword => ("The zip needs a password", "Tệp zip cần mật khẩu"),
            Self::TooLargeForFormat => ("Image too large for the format", "Ảnh quá lớn so với định dạng"),
            Self::Gone => ("The result is no longer there", "Tệp kết quả không còn ở đó"),
            Self::Windows => ("Windows error", "Lỗi Windows"),
        }
    }

    /// Its number in a worker's message; only the same exe reads it back.
    pub fn from_code(code: u8) -> Option<Self> { Self::ALL.into_iter().find(|r| *r as u8 == code) }

    pub const fn key(self) -> &'static str { self.label().0 }

    /// The text that is stored and that `parse` reads back.
    pub fn text(self, detail: &str) -> String {
        if detail.is_empty() { self.key().into() } else { format!("{}: {detail}", self.key()) }
    }

    /// Reads any text of an error: one of `text`, or one in the words of `std`, as new errors and the history of v0.4 have
    /// it. Then the detail is all of it.
    pub fn parse(text: &str) -> (Self, &str) {
        Self::ALL.into_iter()
            .find_map(|r| match text.strip_prefix(r.key())? { "" => Some((r, "")), rest => Some((r, rest.strip_prefix(": ")?)) })
            .unwrap_or_else(|| (match os_code(text) {
                Some(2 | 3) => Self::NotFound,
                Some(5 | 19) => Self::NoAccess,
                Some(32 | 33) => Self::InUse,
                Some(39 | 112) => Self::DiskFull,
                Some(8 | 14 | 1455) => Self::NoMemory,
                Some(21 | 51 | 53 | 55 | 59 | 64 | 67 | 121 | 1167 | 1222 | 1231 | 1232) => Self::NoAnswer,
                Some(17) => Self::FolderToOtherDrive, // a file is copied there instead, see `output::rename_no_replace`
                Some(_) => Self::Windows,
                None if text.starts_with("Cannot decode ") || text.starts_with("Cannot read SVG ") => Self::Damaged, // v0.4
                None if text == "no free output name" => Self::NoFreeName, // v0.4
                None => Self::Internal,
            }, text))
    }
}

/// The number of Windows at the end of an `io::Error`: "Access is denied. (os error 5)".
pub fn os_code(text: &str) -> Option<u32> { text.strip_suffix(')')?.rsplit_once("(os error ")?.1.parse().ok() }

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
    fn other_texts_stay_whole_and_get_a_reason() {
        for (text, r) in [("Cannot read C:\\(os error 5)\\a.png: In use. (os error 32)", Reason::InUse), ("Access is denied. (os error 5)", Reason::NoAccess), ("i/o error: x (os error 112)", Reason::DiskFull),
            ("The network path was not found. (os error 53)", Reason::NoAnswer), ("Odd (os error 1117)", Reason::Windows), (r"Cannot decode D:\a.png: unexpected end of file", Reason::Damaged),
            ("Cancelled by policy", Reason::Internal), ("(os error x)", Reason::Internal)] {
            assert_eq!(Reason::parse(text), (r, text), "a key is a whole word");
            assert_eq!(Reason::parse(&r.text(text)), (r, text), "as it is stored");
        }
    }
}
