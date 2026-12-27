//! English and Vietnamese. Both texts stand next to each other where they are used: `ui.lang.tr("Close", "Đóng")`.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang { En, Vi }

impl Lang {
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
