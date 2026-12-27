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
}
