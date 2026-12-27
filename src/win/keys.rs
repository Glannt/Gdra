//! The global shortcuts: how they are saved, named and checked. Nothing here asks Windows.
use crate::domain::registry::Text;

/// The shortcuts in the setting `hotkeys`, in their saved order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shortcut { Wheel, Clipboard, Pause, Open }

impl Shortcut {
    pub const ALL: [Self; 4] = [Self::Wheel, Self::Clipboard, Self::Pause, Self::Open];

    pub fn label(self) -> Text {
        match self {
            Self::Wheel => ("Wheel for selected files", "Vòng thao tác cho tệp đang chọn"),
            Self::Clipboard => ("Save clipboard as a file", "Lưu clipboard thành tệp"),
            Self::Pause => ("Pause or resume", "Tạm dừng hoặc bật lại"),
            Self::Open => ("Open Gdra", "Mở Gdra"),
        }
    }
}

pub const ALT: u32 = 1;
pub const CTRL: u32 = 2;
pub const SHIFT: u32 = 4;
pub const WIN: u32 = 8;

/// Keys pressed together: MOD_* flags of Windows and a virtual-key code; `vk` 0 = off.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Combo { pub mods: u32, pub vk: u32 }

impl Combo {
    pub const OFF: Self = Self { mods: 0, vk: 0 };

    /// Key caps in reading order, modifiers first. Empty when it is off.
    pub fn caps(self) -> Vec<String> {
        if self.vk == 0 { return Vec::new(); }
        let mods = [(WIN, "Win"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")].iter().filter(|(bit, _)| self.mods & bit != 0).map(|(_, name)| name.to_string());
        mods.chain([name(self.vk)]).collect()
    }
}

/// All shortcuts of the setting. An older list is shorter; what is missing is off.
pub fn parse(hotkeys: &str) -> [Combo; 4] {
    let mut all = [Combo::OFF; 4];
    for (slot, s) in all.iter_mut().zip(hotkeys.split(';')) {
        if let Some((Ok(mods), Ok(vk))) = s.split_once(':').map(|(m, k)| (m.parse(), k.parse())) { *slot = Combo { mods, vk }; }
    }
    all
}

pub fn print(all: &[Combo; 4]) -> String { all.map(|c| format!("{}:{}", c.mods, c.vk)).join(";") }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Problem { /** It would take a key from normal typing. */ NoModifier, UsedBy(Shortcut) }

/// Why `combo` cannot be the shortcut `which`.
pub fn problem(all: &[Combo; 4], which: Shortcut, combo: Combo) -> Option<Problem> {
    if combo.vk == 0 { return None; }
    if combo.mods & (ALT | CTRL | WIN) == 0 { return Some(Problem::NoModifier); }
    Shortcut::ALL.into_iter().find(|s| *s != which && all[*s as usize] == combo).map(Problem::UsedBy)
}

/// What is printed on the key.
pub fn name(vk: u32) -> String {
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
        let caps = |s: &str| parse(s).map(Combo::caps);
        assert_eq!(caps("3:32;12:86;0:0;1:112"), [vec!["Ctrl", "Alt", "Space"], vec!["Win", "Shift", "V"], vec![], vec!["Alt", "F1"]]);
        assert_eq!(caps("3:32")[Shortcut::Open as usize], [""; 0], "an older list is shorter");
        assert_eq!(["2:107", "6:220", "10:90"].map(|s| caps(s)[0].join("+")), ["Ctrl+Num Plus", "Ctrl+Shift+\\", "Win+Ctrl+Z"]);
    }

    #[test]
    fn the_setting_reads_back() {
        let default = crate::domain::settings::Settings::default();
        assert_eq!(print(&parse(default.get("hotkeys"))), default.get("hotkeys"));
    }

    #[test]
    fn a_shortcut_needs_a_modifier_and_must_be_free() {
        let all = parse("3:32;3:86;0:0;0:0");
        let check = |which, mods, vk| problem(&all, which, Combo { mods, vk });
        assert_eq!(check(Shortcut::Pause, SHIFT, 0x41), Some(Problem::NoModifier), "Shift+A is typing");
        assert_eq!(check(Shortcut::Pause, 3, 0x20), Some(Problem::UsedBy(Shortcut::Wheel)));
        assert_eq!(check(Shortcut::Wheel, 3, 0x20), None, "its own keys");
        assert_eq!((check(Shortcut::Pause, CTRL, 0x50), check(Shortcut::Pause, WIN, 0x45)), (None, None));
        assert_eq!(check(Shortcut::Pause, 0, 0), None, "off is always possible, also twice");
    }
}
