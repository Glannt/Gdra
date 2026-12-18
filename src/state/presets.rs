//! Saved compression presets (SPEC S30, image domain): compression mode, quality and resize box under a name.
//! The output format is not part of a preset, so one preset works on both the Compress and Convert pages.
use crate::models::conversion::Compression;
use super::app_state::AppState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset { pub name: String, pub compression: Compression, pub quality: u8, pub resize: Option<(u32, u32)> }

impl Preset {
    pub fn capture(name: &str, s: &AppState) -> Self {
        Self { name: name.trim().replace(['|', '\n'], " "), compression: s.settings.compression, quality: s.settings.quality,
            resize: s.resize_enabled.then_some((s.resize_w, s.resize_h)) }
    }

    pub fn apply(&self, s: &mut AppState) {
        s.settings.compression = self.compression;
        if let Compression::TargetKb(kb) = self.compression { s.target_kb = kb; }
        s.settings.quality = self.quality;
        s.resize_enabled = self.resize.is_some();
        if let Some((w, h)) = self.resize { (s.resize_w, s.resize_h) = (w, h); }
    }

    /// True when the page's current settings are exactly this preset (its chip shows as selected).
    pub fn matches(&self, s: &AppState) -> bool { *self == Self::capture(&self.name, s) }

    /// One line: `name|mode|quality|w|h` (mode: b, s or a size in KB; w = h = 0 means no resize).
    fn line(&self) -> String {
        let mode = match self.compression { Compression::Balanced => "b".to_string(), Compression::Smallest => "s".into(), Compression::TargetKb(kb) => kb.to_string() };
        let (w, h) = self.resize.unwrap_or((0, 0));
        format!("{}|{mode}|{}|{w}|{h}", self.name, self.quality)
    }

    fn parse(line: &str) -> Option<Self> {
        let f: Vec<&str> = line.split('|').collect();
        let [name, mode, q, w, h] = f[..] else { return None };
        let compression = match mode { "b" => Compression::Balanced, "s" => Compression::Smallest, kb => Compression::TargetKb(kb.parse().ok().filter(|k| *k >= 5)?) };
        let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
        Some(Self { name: name.to_string(), compression, quality: q.parse().ok().filter(|q| (1..=100).contains(q))?,
            resize: (w > 0 && h > 0).then_some((w, h)) }).filter(|p| !p.name.is_empty())
    }
}

/// Built-in presets, shown when the user has saved none.
pub fn defaults() -> Vec<Preset> {
    vec![
        Preset { name: "Web".into(), compression: Compression::Balanced, quality: 80, resize: Some((1920, 1920)) },
        Preset { name: "Email".into(), compression: Compression::TargetKb(300), quality: 75, resize: Some((1280, 1280)) },
        Preset { name: "Archive".into(), compression: Compression::Smallest, quality: 92, resize: None },
    ]
}

pub fn save(list: &[Preset]) -> String { list.iter().map(Preset::line).collect::<Vec<_>>().join("\n") }

/// Bad lines are skipped, not fatal: a hand-edited or older store still loads.
pub fn load(text: &str) -> Vec<Preset> { text.lines().filter_map(Preset::parse).collect() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_bad_lines() {
        let list = defaults();
        assert_eq!(load(&save(&list)), list);
        assert!(load("x|b|0|0|0\n|b|80|0|0\nonly|two\nok|z|80|0|0").is_empty(), "quality 0, empty name, short line, bad mode");
    }

    #[test]
    fn estimate_scales_the_sample_and_respects_the_limit() {
        let mut s = AppState::default();
        assert_eq!(s.estimate_output(100, 40), None, "empty queue");
        let file = |n: u64| crate::models::image_file::ImageFile { path: "a.png".into(), name: "a.png".into(), size_bytes: n, width: None, height: None,
            format: "PNG".into(), output_size: None, output_path: None, status: crate::models::image_file::FileStatus::Queued, scan: None };
        s.files = vec![file(1000), file(3000)];
        assert_eq!(s.estimate_output(100, 40), Some(1600));
        s.settings.compression = Compression::TargetKb(1); // 1024 bytes each at most
        assert_eq!(s.estimate_output(100, 40), Some(400 + 1024));
        assert_eq!(s.estimate_output(0, 40), None);
    }

    #[test]
    fn capture_then_apply() {
        let mut s = AppState::default();
        defaults()[1].apply(&mut s);
        let p = Preset::capture("a|b", &s);
        assert_eq!((p.name.as_str(), p.compression, p.resize), ("a b", Compression::TargetKb(300), Some((1280, 1280))));
        assert!(defaults()[1].matches(&s));
    }
}
