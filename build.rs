//! Gives Gdra.exe its icon in Explorer, the taskbar and Alt+Tab.
//!
//! Writes a compiled resource file (.res) holding assets/app.ico straight from the bytes and passes it to the MSVC
//! linker, so no resource compiler (rc.exe, Windows SDK) and no extra crate is needed to build.
//! Regenerate the .ico after changing assets/logo-source.png: `cargo test -- --ignored write_app_ico`.

use std::{env, fs, path::PathBuf};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;
/// Resource id of the icon group; the lowest id is the one Explorer shows.
const GROUP_ID: u16 = 1;
const LANG_EN_US: u16 = 0x0409;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=THIRD-PARTY-LICENSES.txt");
    licences();
    let windows_msvc = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !windows_msvc { return; }
    let ico = fs::read("assets/app.ico").expect("assets/app.ico");
    let mut res = icon_res(&ico).expect("assets/app.ico is not a valid icon file");
    entry(&mut res, RT_VERSION, 1, &version_info(&env::var("CARGO_PKG_VERSION").unwrap()), 0x0030); // MOVEABLE | PURE
    // Application manifest (id 1): asInvoker, Windows 10/11, per-monitor DPI, long paths, common controls v6.
    entry(&mut res, RT_MANIFEST, 1, &fs::read("assets/app.manifest").expect("assets/app.manifest"), 0x0030);
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("app.res");
    fs::write(&out, res).unwrap();
    // link.exe takes .res files as inputs. Only the binaries get it (test and lib links do not need an icon).
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// .ico file -> .res file: one RT_ICON per image plus the RT_GROUP_ICON that lists them.
fn icon_res(ico: &[u8]) -> Option<Vec<u8>> {
    let u16_at = |o: usize| Some(u16::from_le_bytes(ico.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(ico.get(o..o + 4)?.try_into().ok()?));
    if u16_at(0)? != 0 || u16_at(2)? != 1 { return None; }
    let count = u16_at(4)? as usize;
    let mut res = Vec::new();
    // A .res file starts with an empty entry that marks the format.
    entry(&mut res, 0, 0, &[], 0);
    let mut group = Vec::new();
    for v in [0u16, 1, count as u16] { group.extend(v.to_le_bytes()); }
    for k in 0..count {
        let e = 6 + 16 * k;
        let (len, off) = (u32_at(e + 8)? as usize, u32_at(e + 12)? as usize);
        let image = ico.get(off..off.checked_add(len)?)?;
        let id = k as u16 + 1;
        entry(&mut res, RT_ICON, id, image, 0x1010); // MOVEABLE | DISCARDABLE
        // GRPICONDIRENTRY: the ICONDIRENTRY's first 12 bytes, then the RT_ICON id instead of a file offset.
        group.extend(ico.get(e..e + 12)?);
        group.extend(id.to_le_bytes());
    }
    entry(&mut res, RT_GROUP_ICON, GROUP_ID, &group, 0x1030); // MOVEABLE | PURE | DISCARDABLE
    Some(res)
}

/// One RESOURCEHEADER (numeric type and name) followed by its data, padded to 4 bytes.
fn entry(res: &mut Vec<u8>, kind: u16, name: u16, data: &[u8], flags: u16) {
    let lang = if kind == 0 { 0 } else { LANG_EN_US };
    res.extend((data.len() as u32).to_le_bytes()); // DataSize
    res.extend(32u32.to_le_bytes()); // HeaderSize
    for v in [0xFFFF, kind, 0xFFFF, name] { res.extend(v.to_le_bytes()); } // TYPE, NAME as ordinals
    res.extend(0u32.to_le_bytes()); // DataVersion
    res.extend(flags.to_le_bytes()); // MemoryFlags
    res.extend(lang.to_le_bytes()); // LanguageId
    res.extend(0u32.to_le_bytes()); // Version
    res.extend(0u32.to_le_bytes()); // Characteristics
    res.extend(data);
    while !res.len().is_multiple_of(4) { res.push(0); }
}

/// THIRD-PARTY-LICENSES.txt (made by scripts/third-party-licenses.ps1), deflated into OUT_DIR so the exe carries the
/// notices its open-source parts require; General › About opens them. Missing file: an empty notice.
fn licences() {
    let text = fs::read("THIRD-PARTY-LICENSES.txt").unwrap_or_default();
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("licenses.deflate");
    fs::write(out, miniz_oxide::deflate::compress_to_vec(&text, 9)).unwrap();
}

/// VS_VERSIONINFO: what Explorer shows under Properties › Details (product name, version, copyright).
fn version_info(version: &str) -> Vec<u8> {
    let n: Vec<u32> = version.split(['.', '-']).take(3).map(|p| p.parse().unwrap_or(0)).collect();
    let (major, minor, patch) = (n[0], n.get(1).copied().unwrap_or(0), n.get(2).copied().unwrap_or(0));
    let mut fixed = Vec::new();
    for v in [0xFEEF04BD, 0x0001_0000, major << 16 | minor, patch << 16, major << 16 | minor, patch << 16,
        0x3F, 0, 0x0004_0004 /* VOS_NT_WINDOWS32 */, 1 /* VFT_APP */, 0, 0, 0u32] { fixed.extend(v.to_le_bytes()); }
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "Gdra contributors"), ("FileDescription", "Gdra"), ("FileVersion", version), ("InternalName", "Gdra"),
        ("LegalCopyright", "Copyright (c) 2026 Gdra contributors. MIT License."), ("OriginalFilename", "Gdra.exe"),
        ("ProductName", "Gdra"), ("ProductVersion", version),
    ].iter().map(|(k, v)| { let w = utf16z(v); node(k, &w, (w.len() / 2) as u16, true, &[]) }).collect();
    let table = node("040904B0", &[], 0, true, &strings); // US English, Unicode
    let string_info = node("StringFileInfo", &[], 0, true, &[table]);
    let translation = node("Translation", &[0x09, 0x04, 0xB0, 0x04], 4, false, &[]);
    let var_info = node("VarFileInfo", &[], 0, true, &[translation]);
    node("VS_VERSION_INFO", &fixed, fixed.len() as u16, false, &[string_info, var_info])
}

fn utf16z(s: &str) -> Vec<u8> { s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() }

/// One version-resource block: wLength, wValueLength, wType (1 = text), key, value, children, each 4-byte aligned.
fn node(key: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend(value_len.to_le_bytes());
    b.extend((text as u16).to_le_bytes());
    b.extend(utf16z(key));
    while b.len() % 4 != 0 { b.push(0); }
    b.extend(value);
    for c in children { while b.len() % 4 != 0 { b.push(0); } b.extend(c); }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}
