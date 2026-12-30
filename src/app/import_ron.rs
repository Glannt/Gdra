//! Reads the settings of v0.4 once: `app.ron`, a flat RON map of strings written by eframe.
use crate::domain::settings::{Settings, Window};
use std::collections::BTreeMap;

/// Same key, same value.
const SAME: [&str; 19] = ["lang", "theme_mode", "convert_format", "auto_scan", "defender", "clamav", "deep_scan", "wheel_motion_off", "presets",
    "start_minimized", "notifications", "english_suffix", "history_days", "hotkeys", "trigger", "dwell_ms", "wheel_season", "wheel_hidden", "wheel_order"];

/// `None` when the text is not such a map. Values that v0.5 would not accept keep their default.
pub fn import(text: &str) -> Option<Settings> {
    let old = strings(text)?;
    let get = |k: &str| old.get(k).map_or("", String::as_str);
    let mut s = Settings::default();
    s.set("onboarded", "1"); // the first-run guide is for those who do not know Gdra
    for k in SAME { if let Some(v) = old.get(k) { s.set(k, v); } }
    // From before there were several shortcuts: it takes the first place.
    if get("hotkeys").is_empty() && let Some((_, others)) = s.get("hotkeys").split_once(';') {
        s.set("hotkeys", &format!("{};{others}", get("hotkey")));
    }
    s.set("transparency", get("acrylic"));
    // Tabs 0 (Compress) and 1 (Convert) are one page now; they differ in where the format choice starts.
    s.set("page", match get("tab") { "2" => "scan", "3" => "activity", "4" => "general", _ => "images" });
    s.set("keep_format", if get("tab") == "1" { "0" } else { "1" });
    if let Some(w) = window(get("window")) { s.set("window", &w.to_string()); }
    Some(s)
}

/// eframe's window state is nested RON; the four values needed are picked out by name.
fn window(text: &str) -> Option<Window> {
    let after = |text: &'static str| move |t: &str| t.split_once(text).map(|(_, r)| r.to_string());
    let number = |t: &str, name: &'static str| after(name)(t)?.split([',', ')']).next()?.trim().parse::<f64>().ok();
    let pair = |name: &'static str| {
        let t = after(name)(text)?;
        let t = t.strip_prefix("Some(").unwrap_or(&t).strip_prefix('(')?; // else `None`: the next x belongs to something else
        Some((number(t, "x:")?, number(t, "y:")?))
    };
    let ((x, y), (w, h)) = (pair("outer_position_pixels:")?, pair("inner_size_points:")?);
    Some(Window { x: x as i32, y: y as i32, w: w as f32, h: h as f32, scale: number(text, "scale_factor:")? as f32, maximized: text.contains("maximized:true") })
}

/// `{ "key": "value", ... }` and nothing else.
fn strings(text: &str) -> Option<BTreeMap<String, String>> {
    let mut map = BTreeMap::new();
    let mut rest = text.trim_start().strip_prefix('{')?.trim_start();
    while !rest.starts_with('}') {
        let (key, r) = string(rest)?;
        let (value, r) = string(r.trim_start().strip_prefix(':')?.trim_start())?;
        map.insert(key, value);
        let r = r.trim_start();
        rest = match r.strip_prefix(',') { Some(r) => r.trim_start(), None if r.starts_with('}') => r, None => return None };
    }
    rest[1..].trim().is_empty().then_some(map)
}

/// A quoted string at the start of `text`, and what follows it.
fn string(text: &str) -> Option<(String, &str)> {
    let mut chars = text.strip_prefix('"')?.chars();
    let mut out = String::new();
    loop {
        match chars.next()? {
            '"' => return Some((out, chars.as_str())),
            '\\' => out.push(match chars.next()? {
                c @ ('"' | '\\' | '\'') => c,
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '0' => '\0',
                'u' => {
                    let (hex, r) = chars.as_str().strip_prefix('{')?.split_once('}')?;
                    chars = r.chars();
                    char::from_u32(u32::from_str_radix(hex, 16).ok()?)?
                }
                _ => return None,
            }),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes() {
        let m = strings(r#"{"a": "\"q\" \\ \n\r\t\0\' \u{1ea2}", "b":"",}"#).unwrap();
        assert_eq!(m["a"], "\"q\" \\ \n\r\t\0' Ả");
        assert_eq!(m["b"], "");
        assert!(strings("{}").unwrap().is_empty());
    }

    #[test]
    fn anything_else_is_refused() {
        for t in ["", "{", "{\"a\": \"b\"", "{\"a\": 1}", "{\"a\": \"b\" \"c\": \"d\"}", "{\"a\": \"\\x\"}", "{\"a\": \"\\u{110000}\"}", "{} x", "(a: \"b\")"] {
            assert!(strings(t).is_none(), "{t}");
        }
    }

    /// The fixture was written by v0.4.1 itself.
    #[test]
    fn every_key_of_v041_is_known() {
        let old = strings(include_str!("../../tests/fixtures/app.ron")).unwrap();
        let others: Vec<&str> = old.keys().map(String::as_str).filter(|k| !SAME.contains(k)).collect();
        // `import` handles four of them by name; `egui` and `glass_tint` mean nothing in v0.5.
        assert_eq!(others, ["acrylic", "egui", "glass_tint", "onboarded", "tab", "window"]);
        assert!(SAME.iter().all(|k| old.contains_key(*k)));
    }

    #[test]
    fn older_files() {
        let s = import(r#"{"hotkey": "2:71", "tab": "0"}"#).unwrap();
        assert_eq!(s.get("hotkeys"), "2:71;3:86;0:0;0:0");
        assert_eq!((s.get("page"), s.flag("keep_format")), ("images", true));
        let s = import(r#"{"hotkey": "2:71", "hotkeys": "3:65;0:0;0:0;0:0", "dwell_ms": "x"}"#).unwrap();
        assert_eq!((s.get("hotkeys"), s.int("dwell_ms")), ("3:65;0:0;0:0;0:0", 1000));
        let mut known = Settings::default();
        known.set("onboarded", "1");
        assert_eq!(import("{}").unwrap(), known, "someone who used Gdra before sees no guide");
    }

    #[test]
    fn a_window_without_a_position_is_not_guessed() {
        assert_eq!(window("(normal_geometry:(outer_position_pixels:None,scale_factor:1.0,inner_size_points:(x:900.0,y:600.0)),maximized:false)"), None);
        assert_eq!(window("(inner_position_pixels:Some((x:1.0,y:2.0)),outer_position_pixels:Some((x:-7.0,y:30.0)),fullscreen:false,maximized:true,inner_size_points:Some((x:900.0,y:600.5)),scale_factor:1.5)"),
            Some(Window { x: -7, y: 30, w: 900.0, h: 600.5, scale: 1.5, maximized: true }));
    }
}
