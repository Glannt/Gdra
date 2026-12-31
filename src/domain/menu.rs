//! The menu "Gdra" of Explorer as registry keys. Only says which keys there are and what is in them; `win::verb` writes
//! them. Every item names the same COM object, which learns from Explorer which item was chosen for which files.
use super::{capability::AUDIO_EXTENSIONS, conversion::SUPPORTED_EXTENSIONS, registry::Text};

/// The item that opens the wheel; all others are operations of the registry.
pub const WHEEL: &str = "wheel";

struct Item { id: &'static str, /** A line comes before it. */ line: bool, text: Text }
const fn item(id: &'static str, line: bool, text: Text) -> Item { Item { id, line, text } }
const ALL: Text = ("All actions…", "Tất cả thao tác…");

struct Menu {
    name: &'static str,
    /// Without this module its files have the menu for any file.
    module: Option<&'static str>,
    items: &'static [Item],
}

static IMAGE: Menu = Menu { name: "Image", module: Some("images"), items: &[
    item("convert.image.png", false, ("Convert to PNG", "Chuyển sang PNG")),
    item("convert.image.jpg", false, ("Convert to JPG", "Chuyển sang JPG")),
    item("convert.image.webp", false, ("Convert to WebP", "Chuyển sang WebP")),
    item("convert.image.avif", false, ("Convert to AVIF", "Chuyển sang AVIF")),
    item("tool.image.compress.high", true, ("Compress, high quality", "Nén, chất lượng cao")),
    item("tool.image.compress.medium", false, ("Compress, balanced", "Nén, cân bằng")),
    item("tool.image.compress.small", false, ("Compress, smallest", "Nén, nhỏ nhất")),
    item("tool.image.edit", true, ("Edit…", "Chỉnh sửa…")),
    item(WHEEL, false, ALL),
] };
static AUDIO: Menu = Menu { name: "Audio", module: Some("audio"), items: &[
    item("convert.audio.mp3", false, ("Convert to MP3", "Chuyển sang MP3")),
    item("convert.audio.wav", false, ("Convert to WAV", "Chuyển sang WAV")),
    item(WHEEL, true, ALL),
] };
static ZIP: Menu = Menu { name: "Zip", module: Some("files"), items: &[item("action.extract", false, ("Extract here", "Giải nén tại đây")), item(WHEEL, true, ALL)] };
/// Other files, and folders.
static ANY: Menu = Menu { name: "Any", module: None, items: &[item("action.zip", false, ("Compress to ZIP", "Nén thành ZIP")), item(WHEEL, true, ALL)] };

/// Where the menu is written. All of it lies below keys that have `name` or `clsid` in their path.
#[derive(Clone, Copy)]
pub struct Place {
    /// The classes of the user, below HKEY_CURRENT_USER.
    pub base: &'static str,
    pub name: &'static str,
    pub clsid: &'static str,
    images: &'static [&'static str],
    audio: &'static [&'static str],
    zip: &'static [&'static str],
    /// Keys whose files, or folders, get the menu when they have no better one.
    any: &'static [&'static str],
}

pub const PLACE: Place = Place { base: r"Software\Classes", name: "Gdra", clsid: "{A029D91A-A736-4D6C-8FB9-BF48ACC5A90D}", images: SUPPORTED_EXTENSIONS, audio: AUDIO_EXTENSIONS, zip: &["zip"], any: &["*", "Directory"] };

/// For tests and measuring beside the menu of the user: only for file types that do not exist.
pub const TRIAL: Place = Place { base: r"Software\Classes", name: "GdraTest", clsid: "{DF844D57-E85F-4724-B9B6-10E456E4909D}", images: &["gdratest"], audio: &["gdratesta"], zip: &["gdratestz"], any: &[r"SystemFileAssociations\.gdratesto"] };

#[derive(Debug, Clone, PartialEq)]
pub enum Value { Text(String), Number(u32) }

/// A registry key below HKEY_CURRENT_USER with its values; the name "" is the default value.
#[derive(Debug, Clone, PartialEq)]
pub struct Key { pub path: String, pub values: Vec<(&'static str, Value)> }

/// Explorer draws a line before an item with these `CommandFlags`.
const LINE_BEFORE: u32 = 0x20;

impl Place {
    fn menus(&self) -> [(&'static Menu, &'static [&'static str]); 3] { [(&IMAGE, self.images), (&AUDIO, self.audio), (&ZIP, self.zip)] }
    fn entry(&self, at: &str) -> String { format!(r"{}\{at}\shell\{}", self.base, self.name) }
    fn of_type(&self, extension: &str) -> String { self.entry(&format!(r"SystemFileAssociations\.{extension}")) }
    /// Relative to the classes, as Explorer wants it.
    fn submenu(&self, m: &Menu) -> String { format!("{}.Menu.{}", self.name, m.name) }
    fn class(&self) -> String { format!(r"{}\CLSID\{}", self.base, self.clsid) }
    /// Holds the command that starts Gdra for a click.
    pub fn server(&self) -> String { format!(r"{}\LocalServer32", self.class()) }

    /// Everything the menu can consist of, whatever the settings: with these keys and all below them it is gone.
    pub fn roots(&self) -> Vec<String> {
        let types = self.menus().into_iter().flat_map(|m| m.1).map(|e| self.of_type(e));
        let submenus = [&IMAGE, &AUDIO, &ZIP, &ANY].map(|m| format!(r"{}\{}", self.base, self.submenu(m)));
        types.chain(self.any.iter().map(|a| self.entry(a))).chain(submenus).chain([self.class()]).collect()
    }

    /// The menu for these settings; nothing when no module offers anything. `exe`: the path of Gdra. `args`: what it
    /// needs beside the path when Explorer starts it.
    pub fn keys(&self, exe: &str, args: &str, vietnamese: bool, is_on: impl Fn(&str) -> bool) -> Vec<Key> {
        let text = |t: Text| Value::Text(if vietnamese { t.1 } else { t.0 }.into());
        let plain = |t: &str| Value::Text(t.into());
        // An item whose module is off would do nothing.
        let offered = |i: &&Item| if i.id == WHEEL { is_on("wheel") } else { super::modules::ops(|m| is_on(m.id)).any(|d| d.id == i.id) };
        let mut entries = Vec::new();
        let mut keys = Vec::new();
        let on = self.menus().into_iter().filter(|(m, _)| m.module.is_none_or(&is_on)).map(|(m, types)| (m, types.iter().map(|t| self.of_type(t)).collect::<Vec<_>>()));
        for (m, at) in on.chain([(&ANY, self.any.iter().map(|a| self.entry(a)).collect())]) {
            let items: Vec<&Item> = m.items.iter().filter(offered).collect();
            if items.is_empty() { continue; }
            for (i, item) in items.into_iter().enumerate() {
                // Explorer sorts by the name of the key.
                let path = format!(r"{}\{}\shell\{:02}.{}", self.base, self.submenu(m), (i + 1) * 10, item.id);
                let mut values = vec![("MUIVerb", text(item.text)), ("MultiSelectModel", plain("Player"))];
                if item.line && i > 0 { values.push(("CommandFlags", Value::Number(LINE_BEFORE))); }
                keys.push(Key { path: path.clone(), values });
                keys.push(Key { path: format!(r"{path}\command"), values: vec![("DelegateExecute", plain(self.clsid))] });
            }
            entries.extend(at.into_iter().map(|path| Key { path, values: vec![("MUIVerb", plain("Gdra")), ("Icon", Value::Text(format!("\"{exe}\",0"))), ("MultiSelectModel", plain("Player")), ("ExtendedSubCommandsKey", Value::Text(self.submenu(m)))] }));
        }
        if keys.is_empty() { return keys; }
        keys.push(Key { path: self.class(), values: vec![("", plain("Gdra"))] });
        keys.push(Key { path: self.server(), values: vec![("", Value::Text(command(exe, args)))] });
        // Last, so that no entry is there before what it needs.
        keys.extend(entries);
        keys
    }
}

/// What starts Gdra for a click. Without the quotes Windows would try every part of a path with spaces.
pub fn command(exe: &str, args: &str) -> String { if args.is_empty() { format!("\"{exe}\"") } else { format!("\"{exe}\" {args}") } }

/// The id of the item whose key has this name; `None` for a name that is in no menu.
pub fn chosen(verb: &str) -> Option<&'static str> {
    let (number, id) = verb.split_once('.')?;
    if number.len() != 2 || !number.bytes().all(|b| b.is_ascii_digit()) { return None; }
    [&IMAGE, &AUDIO, &ZIP, &ANY].into_iter().flat_map(|m| m.items).map(|i| i.id).find(|i| *i == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{modules::MODULES, registry};
    use std::collections::{HashMap, HashSet};

    const EXE: &str = r"C:\Program Files\Gdra, mới\Gdra.exe";
    fn keys(vietnamese: bool, off: &[&str]) -> Vec<Key> { PLACE.keys(EXE, "", vietnamese, |m| !off.contains(&m)) }
    fn get<'a>(keys: &'a [Key], path: &str, name: &str) -> Option<&'a str> {
        let k = keys.iter().find(|k| k.path == format!(r"Software\Classes\{path}"))?;
        k.values.iter().find_map(|v| match v { (n, Value::Text(t)) if *n == name => Some(t.as_str()), _ => None })
    }
    /// The items of a menu as Explorer shows them: sorted by key, "-" for a line.
    fn items(keys: &[Key], menu: &str) -> Vec<String> {
        let start = format!(r"Software\Classes\Gdra.Menu.{menu}\shell\");
        let mut found: Vec<&Key> = keys.iter().filter(|k| k.path.strip_prefix(&start).is_some_and(|r| !r.contains('\\'))).collect();
        found.sort_by_key(|k| k.path.to_lowercase());
        let mut out = Vec::new();
        for k in found {
            if k.values.contains(&("CommandFlags", Value::Number(0x20))) { out.push("-".into()); }
            out.extend(k.values.iter().find_map(|v| match v { ("MUIVerb", Value::Text(t)) => Some(t.clone()), _ => None }));
        }
        out
    }

    #[test]
    fn the_menus_are_those_of_the_design() {
        let (en, vi) = (keys(false, &[]), keys(true, &[]));
        assert_eq!(items(&en, "Image"), ["Convert to PNG", "Convert to JPG", "Convert to WebP", "Convert to AVIF", "-", "Compress, high quality", "Compress, balanced", "Compress, smallest", "-", "Edit…", "All actions…"]);
        assert_eq!(items(&vi, "Image"), ["Chuyển sang PNG", "Chuyển sang JPG", "Chuyển sang WebP", "Chuyển sang AVIF", "-", "Nén, chất lượng cao", "Nén, cân bằng", "Nén, nhỏ nhất", "-", "Chỉnh sửa…", "Tất cả thao tác…"]);
        assert_eq!((items(&en, "Audio"), items(&vi, "Audio")), (vec!["Convert to MP3".into(), "Convert to WAV".into(), "-".into(), "All actions…".into()], vec!["Chuyển sang MP3".into(), "Chuyển sang WAV".into(), "-".into(), "Tất cả thao tác…".into()]));
        assert_eq!((items(&en, "Zip"), items(&vi, "Zip")), (vec!["Extract here".into(), "-".into(), "All actions…".into()], vec!["Giải nén tại đây".into(), "-".into(), "Tất cả thao tác…".into()]));
        assert_eq!((items(&en, "Any"), items(&vi, "Any")), (vec!["Compress to ZIP".into(), "-".into(), "All actions…".into()], vec!["Nén thành ZIP".into(), "-".into(), "Tất cả thao tác…".into()]));
    }

    #[test]
    fn every_type_has_one_entry_to_its_menu() {
        let k = keys(false, &[]);
        let expected = SUPPORTED_EXTENSIONS.iter().map(|e| (format!(r"SystemFileAssociations\.{e}"), "Image")).chain(AUDIO_EXTENSIONS.iter().map(|e| (format!(r"SystemFileAssociations\.{e}"), "Audio")))
            .chain([(r"SystemFileAssociations\.zip".into(), "Zip"), ("*".into(), "Any"), ("Directory".into(), "Any")]);
        let mut n = 0;
        for (at, menu) in expected {
            let at = format!(r"{at}\shell\Gdra");
            assert_eq!(get(&k, &at, "ExtendedSubCommandsKey"), Some(&*format!("Gdra.Menu.{menu}")), "{at}");
            assert_eq!((get(&k, &at, "MUIVerb"), get(&k, &at, "MultiSelectModel")), (Some("Gdra"), Some("Player")));
            assert_eq!(get(&k, &at, "Icon"), Some(r#""C:\Program Files\Gdra, mới\Gdra.exe",0"#));
            n += 1;
        }
        assert_eq!(k.iter().filter(|k| k.path.ends_with(r"\shell\Gdra")).count(), n);
    }

    #[test]
    fn every_item_goes_to_the_quoted_exe() {
        let k = keys(false, &[]);
        assert_eq!(get(&k, &format!(r"CLSID\{}\LocalServer32", PLACE.clsid), ""), Some(r#""C:\Program Files\Gdra, mới\Gdra.exe""#));
        let commands: Vec<&Key> = k.iter().filter(|k| k.path.ends_with(r"\command")).collect();
        assert_eq!(commands.len(), 9 + 3 + 2 + 2);
        for c in commands {
            assert_eq!(c.values, [("DelegateExecute", Value::Text(PLACE.clsid.into()))], "no command line of its own");
            let item = k.iter().find(|k| k.path == c.path.trim_end_matches(r"\command")).unwrap();
            assert!(item.values.contains(&("MultiSelectModel", Value::Text("Player".into()))), "or Explorer hides it from 16 files on");
        }
        let trial = TRIAL.keys(r"D:\g.exe", r#"--data "D:\a b""#, false, |_| true);
        assert!(trial.iter().any(|k| k.path == TRIAL.server() && k.values == [("", Value::Text(r#""D:\g.exe" --data "D:\a b""#.into()))]));
    }

    /// All 32 states of the modules that matter, in both languages.
    #[test]
    fn whatever_is_on_the_menu_has_no_dead_item_and_no_loose_end() {
        let all = ["images", "audio", "files", "scan", "wheel"];
        for bits in 0..32_u32 {
            let off: Vec<&str> = all.iter().enumerate().filter(|(i, _)| bits >> i & 1 == 1).map(|(_, m)| *m).collect();
            let on = |m: &str| !off.contains(&m);
            for vietnamese in [false, true] {
                let k = keys(vietnamese, &off);
                let by_path: HashMap<&str, &Key> = k.iter().map(|k| (k.path.as_str(), k)).collect();
                assert_eq!(by_path.len(), k.len(), "no key twice, {off:?}");
                let roots = PLACE.roots();
                for key in &k {
                    assert_eq!(roots.iter().filter(|r| key.path == **r || key.path.starts_with(&format!(r"{r}\"))).count(), 1, "{} is not removed", key.path);
                    if let Some(id) = key.path.rsplit('\\').next().and_then(chosen) {
                        let works = if id == WHEEL { on("wheel") } else { MODULES.iter().any(|m| on(m.id) && m.ops.iter().any(|d| d.id == id)) };
                        assert!(works, "{id} with {off:?} off");
                    }
                }
                for e in k.iter().filter(|k| k.path.ends_with(r"\shell\Gdra")) {
                    let menu = e.values.iter().find_map(|v| match v { ("ExtendedSubCommandsKey", Value::Text(t)) => t.strip_prefix("Gdra.Menu."), _ => None }).unwrap();
                    let shown = items(&k, menu);
                    assert!(!shown.is_empty() && shown[0] != "-", "{menu} with {off:?} off: {shown:?}");
                }
                let menus: HashSet<&str> = ["Image", "Audio", "Zip", "Any"].into_iter().filter(|m| !items(&k, m).is_empty()).collect();
                let expected = [("Image", on("images")), ("Audio", on("audio")), ("Zip", on("files")), ("Any", on("files") || on("wheel"))].into_iter().filter(|m| m.1).map(|m| m.0).collect();
                assert_eq!(menus, expected, "{off:?} off");
                assert_eq!(k.is_empty(), !["images", "audio", "files", "wheel"].into_iter().any(on), "{off:?} off");
            }
        }
    }

    #[test]
    fn the_trial_menu_touches_nothing_real() {
        let real: HashSet<String> = PLACE.roots().into_iter().collect();
        for r in TRIAL.roots() { assert!(!real.contains(&r) && (r.contains("GdraTest") || r.contains(TRIAL.clsid)), "{r}"); }
        for r in TRIAL.roots().iter().filter(|r| r.contains("SystemFileAssociations")) { assert!(r.contains(".gdratest"), "{r}"); }
        for r in real { assert!(r.ends_with(r"\shell\Gdra") || r.contains("Gdra.Menu.") || r.ends_with(PLACE.clsid), "{r} is not only ours"); }
    }

    #[test]
    fn only_names_of_the_menu_are_chosen() {
        assert_eq!((chosen("10.convert.image.png"), chosen("90.wheel"), chosen("20.wheel")), (Some("convert.image.png"), Some(WHEEL), Some(WHEEL)));
        for bad in ["", "wheel", "10", "10.", "10.action.move_to", "1.wheel", "é.wheel", "10.wheel ", "100.wheel", "convert.image.png"] { assert_eq!(chosen(bad), None, "{bad}"); }
        for i in [&IMAGE, &AUDIO, &ZIP, &ANY].into_iter().flat_map(|m| m.items).filter(|i| i.id != WHEEL) { assert!(registry::all().any(|d| d.id == i.id), "{}", i.id); }
    }

    /// The uninstaller finds the menu by the CLSID and lets Gdra remove it.
    #[test]
    fn the_installer_knows_the_menu() {
        let script = include_str!("../../installer/gdra.iss");
        assert!(script.contains(&format!("'{}'", PLACE.server())) && script.contains("'--remove-menu'"));
        // It leaves the menu and the entry of another copy alone, also of one in "Gdra-2" beside "Gdra".
        assert_eq!(script.matches(r#"(Pos(Lowercase(ExpandConstant('"{app}\Gdra.exe"')), Lowercase(Cmd)) = 1)"#).count(), 2);
    }
}
