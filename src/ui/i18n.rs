//! English and Vietnamese. Both texts stand next to each other where they are used: `ui.lang.tr("Close", "Đóng")`.
use crate::{domain::registry::Text, win::system};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang { En, Vi }

impl Lang {
    /// The language for the setting `lang`; "system" follows Windows.
    pub fn of(setting: &str) -> Self {
        match setting { "vi" => Self::Vi, "en" => Self::En, _ => if system::speaks_vietnamese() { Self::Vi } else { Self::En } }
    }

    pub fn pick(self, t: Text) -> &'static str { self.tr(t.0, t.1) }
    pub fn tr<'a>(self, en: &'a str, vi: &'a str) -> &'a str { if self == Self::Vi { vi } else { en } }

    /// A number with a fixed count of decimals: "4.1", in Vietnamese "4,1".
    pub fn number(self, value: f64, decimals: usize) -> String {
        let s = format!("{value:.decimals$}");
        if self == Self::Vi { s.replace('.', ",") } else { s }
    }

    /// The size of a file: "612 KB", "4.1 MB".
    pub fn size(self, bytes: u64) -> String {
        const KB: f64 = 1024.0;
        let n = bytes as f64;
        // The next unit from 1000 on, so there are never more than three digits.
        if n >= 999.5 * KB * KB { format!("{} GB", self.number(n / KB / KB / KB, 1)) }
        else if n >= 999.5 * KB { format!("{} MB", self.number(n / KB / KB, 1)) }
        else { format!("{} KB", (n / KB).ceil()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vietnamese_uses_a_decimal_comma() {
        assert_eq!(Lang::Vi.number(4.06, 1), "4,1");
        assert_eq!(Lang::En.number(4.06, 1), "4.1");
        assert_eq!(Lang::Vi.number(80.0, 0), "80");
    }

    #[test]
    fn sizes_have_at_most_three_digits() {
        let all = [0, 1, 18 << 10, 612 << 10, 1023 << 10, 4_299_162, 999 << 20, 1023 << 20, 5 << 40];
        assert_eq!(all.map(|n| Lang::En.size(n)), ["0 KB", "1 KB", "18 KB", "612 KB", "1.0 MB", "4.1 MB", "999.0 MB", "1.0 GB", "5120.0 GB"]);
        assert_eq!(Lang::Vi.size(4_299_162), "4,1 MB");
    }
}
