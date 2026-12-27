//! Saved compression presets (SPEC S30, image domain): compression mode, quality and resize box under a name.
//! The output format is not part of a preset, so one preset works on both the Compress and Convert pages.
use super::conversion::Compression;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset { pub name: String, pub compression: Compression, pub quality: u8, pub resize: Option<(u32, u32)> }

impl Preset {
    /// A typed name without the characters that separate fields and lines.
    pub fn clean_name(name: &str) -> String { name.replace(['|', '\n', '\r'], " ").trim().into() }

    /// One line: `name|mode|quality|w|h` (mode: b, s or a size in KB; w = h = 0 means no resize).
    fn line(&self) -> String {
        let (w, h) = self.resize.unwrap_or((0, 0));
        format!("{}|{}|{}|{w}|{h}", self.name, self.compression.code(), self.quality)
    }

    fn parse(line: &str) -> Option<Self> {
        let f: Vec<&str> = line.split('|').collect();
        let [name, mode, q, w, h] = f[..] else { return None };
        let compression = Compression::from_code(mode)?;
        let (w, h): (u32, u32) = (w.parse().ok()?, h.parse().ok()?);
        Some(Self { name: name.to_string(), compression, quality: q.parse().ok().filter(|q| (1..=100).contains(q))?,
            resize: (w > 0 && h > 0).then_some((w, h)) }).filter(|p| !p.name.is_empty())
    }
}

/// Built-in presets, shown until the user has saved a list.
pub const DEFAULTS: &str = "Web|b|80|1920|1920\nEmail|300|75|1280|1280\nArchive|s|92|0|0";
pub fn defaults() -> Vec<Preset> { load(DEFAULTS) }

pub fn save(list: &[Preset]) -> String { list.iter().map(Preset::line).collect::<Vec<_>>().join("\n") }

/// Bad lines are skipped, not fatal: a hand-edited or older store still loads.
pub fn load(text: &str) -> Vec<Preset> { text.lines().filter_map(Preset::parse).collect() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_bad_lines() {
        let list = defaults();
        assert_eq!((list.len(), &list[1].compression, list[1].resize), (3, &Compression::TargetKb(300), Some((1280, 1280))));
        assert_eq!(load(&save(&list)), list);
        assert!(load("x|b|0|0|0\n|b|80|0|0\nonly|two\nok|z|80|0|0").is_empty(), "quality 0, empty name, short line, bad mode");
    }
}
