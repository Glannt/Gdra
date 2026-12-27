//! The feature modules. A row is all the rest of the app knows about a module: to add one, add a row here and its
//! operations in `registry`. The switch is saved as `module.<id>` (see `settings`).
use super::registry::{self, Descriptor, Text};

pub struct Module {
    pub id: &'static str,
    pub label: Text,
    pub default_on: bool,
    /// What the module adds to the wheel and the Explorer menu.
    pub ops: &'static [Descriptor],
}

pub static MODULES: &[Module] = &[
    Module { id: "images", label: ("Images", "Ảnh"), default_on: true, ops: registry::IMAGE_OPS },
    Module { id: "audio", label: ("Audio", "Âm thanh"), default_on: true, ops: registry::AUDIO_OPS },
    Module { id: "files", label: ("Files and clipboard", "Tệp và clipboard"), default_on: true, ops: registry::FILE_OPS },
    Module { id: "scan", label: ("Image scan", "Quét ảnh"), default_on: true, ops: &[] },
    Module { id: "wheel", label: ("Wheel", "Vòng thao tác"), default_on: true, ops: &[] },
    // Writes to the registry, so the user turns it on.
    Module { id: "menu", label: ("Explorer menu", "Menu Explorer"), default_on: false, ops: &[] },
];

/// Operations of the modules that are on, in wheel order.
pub fn ops(is_on: impl Fn(&Module) -> bool) -> impl Iterator<Item = Descriptor> {
    MODULES.iter().filter(move |m| is_on(m)).flat_map(|m| m.ops.iter().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_that_is_off_offers_nothing() {
        assert!(ops(|m| m.id != "audio").all(|d| !d.id.contains("audio")));
        assert_eq!(ops(|m| m.id == "audio").count(), 2);
        assert_eq!(ops(|_| true).count(), 32);
    }
}
