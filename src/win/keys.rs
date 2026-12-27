//! Names of keys and shortcuts. A shortcut is saved as MOD_* flags and a virtual-key code; code 0 = off.

/// The shortcuts in the setting `hotkeys`, in their saved order.
#[derive(Clone, Copy)]
pub enum Shortcut { Wheel, Clipboard, Pause, Open }

/// Key caps of a shortcut in reading order, modifiers first. `None` when it is off.
pub fn caps(hotkeys: &str, which: Shortcut) -> Option<Vec<String>> {
    let (mods, vk) = hotkeys.split(';').nth(which as usize)?.split_once(':')?;
    let (mods, vk): (u32, u32) = (mods.parse().ok()?, vk.parse().ok()?);
    if vk == 0 { return None; }
    let mods = [(8, "Win"), (2, "Ctrl"), (1, "Alt"), (4, "Shift")].iter().filter(|(bit, _)| mods & bit != 0).map(|(_, name)| name.to_string());
    Some(mods.chain([name(vk)]).collect())
}

/// What is printed on the key.
fn name(vk: u32) -> String {
    let fixed = match vk {
        0x08 => "Backspace", 0x09 => "Tab", 0x0D => "Enter", 0x10 => "Shift", 0x11 => "Ctrl", 0x12 => "Alt", 0x13 => "Pause",
        0x14 => "Caps Lock", 0x1B => "Esc", 0x20 => "Space", 0x21 => "Page Up", 0x22 => "Page Down", 0x23 => "End", 0x24 => "Home",
        0x25 => "Left", 0x26 => "Up", 0x27 => "Right", 0x28 => "Down", 0x2C => "Print Screen", 0x2D => "Insert", 0x2E => "Delete",
        0x5B | 0x5C => "Win", 0x5D => "Menu", 0x6A => "Num *", 0x6B => "Num Plus", 0x6D => "Num -", 0x6E => "Num .", 0x6F => "Num /",
        0x90 => "Num Lock", 0x91 => "Scroll Lock", 0xBA => ";", 0xBB => "=", 0xBC => ",", 0xBD => "-", 0xBE => ".", 0xBF => "/",
        0xC0 => "`", 0xDB => "[", 0xDC => "\\", 0xDD => "]", 0xDE => "'", _ => "",
    };
    match vk {
        _ if !fixed.is_empty() => fixed.to_string(),
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => format!("Key {vk:#04X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_reads_as_on_the_keyboard() {
        let all = "3:32;12:86;0:0;1:112";
        assert_eq!(caps(all, Shortcut::Wheel).unwrap(), ["Ctrl", "Alt", "Space"]);
        assert_eq!(caps(all, Shortcut::Clipboard).unwrap(), ["Win", "Shift", "V"]);
        assert_eq!(caps(all, Shortcut::Pause), None);
        assert_eq!(caps(all, Shortcut::Open).unwrap(), ["Alt", "F1"]);
        assert_eq!(caps("3:32", Shortcut::Open), None, "an older list is shorter");
    }
}
