//! English / Vietnamese UI strings. `tr(en, vi)` keeps both texts next to the call site.
use std::sync::atomic::{AtomicU8, Ordering};

static LANG: AtomicU8 = AtomicU8::new(0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang { En, Vi }

/// What the user picked; `System` follows the OS language.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choice { System, En, Vi }

impl Choice {
    pub fn key(self) -> &'static str { match self { Self::System => "system", Self::En => "en", Self::Vi => "vi" } }
    pub fn from_key(k: &str) -> Self { match k { "en" => Self::En, "vi" => Self::Vi, _ => Self::System } }
    pub fn label(self) -> &'static str { match self { Self::System => tr("System language", "Theo hệ thống"), Self::En => "English", Self::Vi => "Tiếng Việt" } }
    pub fn resolve(self) -> Lang { match self { Self::En => Lang::En, Self::Vi => Lang::Vi, Self::System => detect() } }
}

/// OS UI language via sys-locale (Windows user locale, macOS preferences, LANG/LC_* on Linux).
pub fn detect() -> Lang { from_locale(sys_locale::get_locale().as_deref()) }

fn from_locale(locale: Option<&str>) -> Lang {
    match locale { Some(l) if l.to_ascii_lowercase().starts_with("vi") => Lang::Vi, _ => Lang::En }
}

pub fn set(lang: Lang) { LANG.store(lang as u8, Ordering::Relaxed); }
pub fn current() -> Lang { if LANG.load(Ordering::Relaxed) == 1 { Lang::Vi } else { Lang::En } }

pub fn tr(en: &'static str, vi: &'static str) -> &'static str { if current() == Lang::Vi { vi } else { en } }
/// Like `tr` for texts that are not static (e.g. read from disk).
pub fn pick<'a>(en: &'a str, vi: &'a str) -> &'a str { if current() == Lang::Vi { vi } else { en } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locale_mapping() {
        assert_eq!(from_locale(Some("vi-VN")), Lang::Vi);
        assert_eq!(from_locale(Some("vi_VN.UTF-8")), Lang::Vi);
        assert_eq!(from_locale(Some("en-US")), Lang::En);
        assert_eq!(from_locale(None), Lang::En);
    }
}
