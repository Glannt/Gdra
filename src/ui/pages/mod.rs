//! One file per page: a function that draws it and changes the settings of the `App`.
pub mod activity;
pub mod audio;
pub mod files;
pub mod general;
pub mod images;
pub mod menu;
pub mod scan;
pub mod wheel;

use super::{canvas::Rect, core::{Id, Ui}, text::{Align, Overflow, Style}, widgets::*};
use crate::{app::{App, Command}, win::keys::{self, Shortcut}};

/// A row with a switch for the setting `flag`. True when the user turned it.
fn flag_row(ui: &mut Ui, id: Id, row: &Row, on: bool) -> bool {
    let mut turned = false;
    setting_row(ui, id, row, 100.0, &mut |ui, r| turned = labelled_switch(ui, id.at(0), r, row.name, on));
    turned
}

/// A row with a text button. True when it was clicked.
fn button_row(ui: &mut Ui, id: Id, row: &Row, label: &str, on: bool) -> bool {
    let (mut clicked, w) = (false, button_width(ui, label, None));
    setting_row(ui, id, row, w, &mut |ui, r| ui.enabled(on, &mut |ui| clicked = button(ui, id.at(0), r, label, None, Look::Normal)));
    clicked
}

/// A row with the keys of a shortcut and a pen to change them.
fn shortcut_row(ui: &mut Ui, id: Id, row: &Row, app: &mut App, which: Shortcut) {
    let off = if which == Shortcut::Pause { ui.lang.tr("Not set", "Chưa đặt") } else { ui.lang.tr("Off", "Tắt") };
    keys_row(ui, id, row, app, Some(which), &keys::parse(app.store.settings().get("hotkeys"))[which as usize].caps(), off);
}

/// `off`: said when there are no keys.
fn keys_row(ui: &mut Ui, id: Id, row: &Row, app: &mut App, which: Option<Shortcut>, caps: &[String], off: &str) {
    let caps: Vec<&str> = caps.iter().map(String::as_str).collect();
    let edit = ui.lang.tr("Edit shortcut", "Sửa phím tắt");
    let w = if caps.is_empty() { ui.text.measure(off, Style::Body, f32::INFINITY).0.ceil() } else { key_caps_width(ui, &caps) };
    setting_row(ui, id, row, w + 8.0 + 32.0, &mut |ui, r: Rect| {
        if caps.is_empty() { label(ui, r.cut_right(40.0), off, Style::Body, Align::Left, Overflow::End, ui.theme.text2); } else { key_caps(ui, r, &caps); }
        if icon_button(ui, id.at(0), r.at_right(32.0, 32.0), icon::EDIT, edit) { app.later(Command::EditShortcut(which)); }
    });
}
