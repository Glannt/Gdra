//! Gives Gdra.exe its icon in Explorer, the taskbar and Alt+Tab.
//!
//! Writes a compiled resource file (.res) holding assets/app.ico straight from the bytes and passes it to the MSVC
//! linker, so no resource compiler (rc.exe, Windows SDK) and no extra crate is needed to build.
//! Regenerate the .ico after changing assets/app.svg: `cargo test -- --ignored write_app_ico`.

use std::{env, fs, path::PathBuf};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// Resource id of the icon group; the lowest id is the one Explorer shows.
const GROUP_ID: u16 = 1;
const LANG_EN_US: u16 = 0x0409;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");
    let windows_msvc = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !windows_msvc { return; }
    let ico = fs::read("assets/app.ico").expect("assets/app.ico");
    let res = icon_res(&ico).expect("assets/app.ico is not a valid icon file");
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
    while res.len() % 4 != 0 { res.push(0); }
}
