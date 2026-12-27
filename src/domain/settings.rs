//! Every saved setting: `KEYS` is the only place that knows a key, its default and which values are good. The file
//! is `gdra-settings 1`, then sorted `key=value` lines. Names and values are those of v0.4.0 where it had them.
use super::{conversion::Compression, modules::MODULES};
use std::{collections::BTreeMap, fmt::Write};

const HEADER: &str = "gdra-settings ";
const VERSION: u32 = 1;

enum Kind {
    Flag,
    Int(u32, u32),
    OneOf(&'static [&'static str]),
    /// See `Compression::from_code`.
    Compression,
    /// Virtual-key code of the wheel key; Esc closes the wheel, so it cannot open it.
    TriggerKey,
    /// Up to four `modifiers:virtual key`, joined by `;`; `0:0` = off.
    Shortcuts,
    Window,
    /// Checked by whoever reads it: presets, lists of operation ids.
    Text,
}

impl Kind {
    fn accepts(&self, v: &str) -> bool {
        let int = |v: &str, lo: u32, hi: u32| v.parse().is_ok_and(|n: u32| (lo..=hi).contains(&n));
        match self {
            Self::Flag => matches!(v, "0" | "1"),
            Self::Int(lo, hi) => int(v, *lo, *hi),
            Self::OneOf(list) => list.contains(&v),
            Self::Compression => Compression::from_code(v).is_some(),
            Self::TriggerKey => int(v, 1, 0xFE) && v != "27",
            Self::Shortcuts => v.split(';').count() <= 4 && v.split(';').all(|s| s.split_once(':').is_some_and(|(m, k)| int(m, 0, 15) && int(k, 0, 0xFE))),
            Self::Window => Window::parse(v).is_some(),
            Self::Text => true,
        }
    }
}

struct Key { name: &'static str, default: &'static str, kind: Kind }
const fn key(name: &'static str, default: &'static str, kind: Kind) -> Key { Key { name, default, kind } }

/// `module.<id>` is not listed: `MODULES` has those.
static KEYS: &[Key] = &[
    key("lang", "system", Kind::OneOf(&["system", "en", "vi"])),
    key("theme_mode", "system", Kind::OneOf(&["system", "light", "dark"])),
    key("transparency", "1", Kind::Flag),
    key("start_minimized", "0", Kind::Flag),
    key("notifications", "1", Kind::Flag),
    key("onboarded", "0", Kind::Flag),
    key("page", "images", Kind::OneOf(&["images", "audio", "files", "scan", "wheel", "menu", "activity", "general"])),
    key("window", "", Kind::Window),
    key("history_days", "30", Kind::Int(1, 365)),
    // Images
    key("keep_format", "1", Kind::Flag),
    key("convert_format", "webp", Kind::OneOf(&["jpg", "png", "webp", "avif", "bmp", "tiff", "gif", "ico", "tga", "qoi"])),
    key("compression", "b", Kind::Compression),
    key("quality", "85", Kind::Int(1, 100)),
    key("avif_speed", "6", Kind::Int(1, 10)),
    key("presets", super::preset::DEFAULTS, Kind::Text),
    key("replace_results", "0", Kind::Flag),
    key("recursive", "1", Kind::Flag),
    // Image scan
    key("auto_scan", "1", Kind::Flag),
    key("defender", "0", Kind::Flag),
    key("clamav", "0", Kind::Flag),
    key("deep_scan", "0", Kind::Flag),
    // Wheel, shortcuts, names of results
    key("hotkeys", "3:32;3:86;0:0;0:0", Kind::Shortcuts),
    key("trigger", "16", Kind::TriggerKey),
    key("dwell_ms", "1000", Kind::Int(200, 2000)),
    key("wheel_motion_off", "0", Kind::Flag),
    key("wheel_season", "5", Kind::Int(0, 5)),
    key("wheel_hidden", "", Kind::Text),
    key("wheel_order", "", Kind::Text),
    key("english_suffix", "0", Kind::Flag),
];

/// Default and check of a key, `None` when this version does not know it.
fn known(name: &str) -> Option<(&'static str, &'static Kind)> {
    if let Some(id) = name.strip_prefix("module.") {
        return MODULES.iter().find(|m| m.id == id).map(|m| (if m.default_on { "1" } else { "0" }, &Kind::Flag));
    }
    KEYS.iter().find(|k| k.name == name).map(|k| (k.default, &k.kind))
}

/// The saved values as text. A key that was never changed is not stored; one with a bad value counts as its default.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings(BTreeMap<String, String>);

#[derive(Debug, PartialEq)]
pub enum Parsed { Current(Settings), Newer(Settings), Damaged }

impl Settings {
    /// Panics on a name that is not in the table: that is a typo in the code, not bad data.
    pub fn get(&self, name: &str) -> &str {
        let (default, kind) = known(name).unwrap_or_else(|| panic!("unknown setting {name}"));
        self.0.get(name).map(String::as_str).filter(|v| kind.accepts(v)).unwrap_or(default)
    }
    pub fn flag(&self, name: &str) -> bool { self.get(name) == "1" }
    pub fn int(&self, name: &str) -> u32 { self.get(name).parse().unwrap_or_default() }
    pub fn module_on(&self, id: &str) -> bool { self.flag(&format!("module.{id}")) }
    /// `None` = never saved: default size, centred.
    pub fn window(&self) -> Option<Window> { Window::parse(self.get("window")) }

    /// Returns true when the value changed and the file must be written. A value the table refuses changes nothing.
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        if self.get(name) == value || !known(name).is_some_and(|(_, kind)| kind.accepts(value)) { return false; }
        self.0.insert(name.to_string(), value.to_string());
        true
    }

    pub fn parse(text: &str) -> Parsed {
        // Older Notepad versions put a byte order mark in front when the user edits the file.
        let mut lines = text.strip_prefix('\u{FEFF}').unwrap_or(text).lines();
        let version = lines.next().and_then(|l| l.strip_prefix(HEADER)).and_then(|v| v.trim_end().parse::<u32>().ok()).filter(|v| *v > 0);
        let Some(version) = version else { return Parsed::Damaged };
        let settings = Self(lines.filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), unescape(v))).collect());
        if version > VERSION { Parsed::Newer(settings) } else { Parsed::Current(settings) }
    }

    pub fn print(&self) -> String {
        let mut out = format!("{HEADER}{VERSION}\n");
        for (k, v) in &self.0 { let _ = writeln!(out, "{k}={}", v.replace('\\', "\\\\").replace('\n', "\\n").replace('\r', "\\r")); }
        out
    }
}

fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars();
    while let Some(c) = chars.next() {
        if c != '\\' { out.push(c); continue; }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') | None => out.push('\\'),
            Some(other) => out.extend(['\\', other]),
        }
    }
    out
}

/// Where the main window was: position in physical pixels, size in points at `scale`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window { pub x: i32, pub y: i32, pub w: f32, pub h: f32, pub scale: f32, pub maximized: bool }

impl Window {
    fn parse(v: &str) -> Option<Self> {
        let f: Vec<&str> = v.split(',').collect();
        let [x, y, w, h, scale, maximized] = f[..] else { return None };
        let size = |s: &str| s.parse().ok().filter(|n: &f32| (0.1..=100_000.0).contains(n));
        Some(Self { x: x.parse().ok()?, y: y.parse().ok()?, w: size(w)?, h: size(h)?, scale: size(scale)?, maximized: maximized == "1" })
    }
}

impl std::fmt::Display for Window {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{},{},{},{},{},{}", self.x, self.y, self.w, self.h, self.scale, self.maximized as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::conversion::OutputFormat;

    fn current(text: &str) -> Settings { match Settings::parse(text) { Parsed::Current(s) => s, other => panic!("{other:?}") } }

    #[test]
    fn defaults_pass_their_own_check() {
        let s = Settings::default();
        for k in KEYS { assert_eq!(s.get(k.name), k.default); assert!(k.name == "window" || k.kind.accepts(k.default), "{}", k.name); }
        for f in OutputFormat::ALL { assert!(Settings::default().set("convert_format", f.extension()) || f.extension() == "webp", "{f:?}"); }
        assert_eq!(s.window(), None);
        assert!(s.module_on("images") && !s.module_on("menu"));
        assert_eq!(crate::domain::preset::load(s.get("presets")), crate::domain::preset::defaults());
    }

    #[test]
    fn every_key_refuses_bad_values_and_falls_back() {
        let bad = [("lang", "fr"), ("theme_mode", ""), ("transparency", "yes"), ("page", "home"), ("window", "1,2,NaN,4,1,0"), ("history_days", "0"),
            ("convert_format", "heic"), ("compression", "4"), ("quality", "101"), ("avif_speed", "0"), ("hotkeys", "3:32;3"), ("trigger", "27"),
            ("dwell_ms", "199"), ("wheel_season", "6"), ("module.wheel", "2")];
        for (k, v) in bad {
            let s = current(&format!("gdra-settings 1\n{k}={v}\n"));
            assert_eq!(s.get(k), known(k).unwrap().0, "{k}={v}");
            assert!(!Settings::default().set(k, v), "{k}={v}");
        }
    }

    #[test]
    fn round_trip_keeps_unknown_keys_and_odd_values() {
        let mut s = current("gdra-settings 1\r\nfuture_key=a=b\\nc\r\nquality=70\r\n");
        assert!(s.set("presets", "a\\n|b|80|0|0\nẢnh|s|70|1|1"));
        assert!(!s.set("quality", "70"), "unchanged");
        let text = s.print();
        assert_eq!(text, "gdra-settings 1\nfuture_key=a=b\\nc\npresets=a\\\\n|b|80|0|0\\nẢnh|s|70|1|1\nquality=70\n");
        assert_eq!(current(&text), s);
    }

    #[test]
    fn header_decides() {
        for text in ["", "quality=70\n", "gdra-settings\n", "gdra-settings x\n", "gdra-settings 0\n", "\0\0\0"] { assert_eq!(Settings::parse(text), Parsed::Damaged, "{text:?}"); }
        assert!(matches!(Settings::parse("gdra-settings 2\nquality=70\n"), Parsed::Newer(s) if s.int("quality") == 70));
        assert_eq!(current("\u{FEFF}gdra-settings 1\nquality=70").int("quality"), 70);
    }

    #[test]
    fn window_round_trip() {
        let w = Window { x: -1200, y: 40, w: 1120.5, h: 700.0, scale: 1.25, maximized: true };
        assert_eq!(Window::parse(&w.to_string()), Some(w));
    }
}
