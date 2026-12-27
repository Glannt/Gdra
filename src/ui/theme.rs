//! The colour tokens of the design, one table per theme. Contrast was computed for these values; do not adjust one alone.
use super::canvas::Color;
use crate::win::system;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT};

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme {
    /// Solid colour behind everything when there is no Mica.
    pub window: Color,
    pub popup: Color,
    pub text: Color,
    pub text2: Color,
    pub disabled: Color,
    pub card: Color,
    pub card_stroke: Color,
    pub divider: Color,
    pub ctl: Color,
    pub ctl_hover: Color,
    pub ctl_press: Color,
    pub ctl_dis: Color,
    pub ctl_stroke: Color,
    /// Edges that carry meaning: switch off, check box, slider track.
    pub strong: Color,
    pub subtle: Color,
    pub subtle_press: Color,
    pub seg_on: Color,
    pub field_edit: Color,
    pub thumb: Color,
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_press: Color,
    pub on_accent: Color,
    pub warning: Color,
    pub danger: Color,
    pub focus: Color,
    pub focus_in: Color,
    pub pop_stroke: Color,
    pub wheel_back: Color,
    pub wheel_item: Color,
    pub wheel_hub: Color,
    /// Fills say nothing here, so a selected row gets a line.
    pub high_contrast: bool,
}

/// What `GetSysColor` answers while Windows is in a contrast theme.
pub struct SysColors {
    pub window: Color,
    pub window_text: Color,
    pub gray_text: Color,
    pub button_face: Color,
    pub button_text: Color,
    pub highlight: Color,
    pub highlight_text: Color,
}

const WHITE: u32 = 0xFFFFFF;
const BLACK: u32 = 0;
const fn solid(rgb: u32) -> Color { Color::new(rgb, 100) }

pub const DARK: Theme = Theme {
    window: solid(0x202020),
    popup: solid(0x2C2C2C),
    text: solid(WHITE),
    text2: Color::new(WHITE, 77),
    disabled: Color::new(WHITE, 36),
    card: Color::new(WHITE, 5),
    card_stroke: Color::new(BLACK, 10),
    divider: Color::new(WHITE, 8),
    ctl: Color::new(WHITE, 6),
    ctl_hover: Color::new(WHITE, 9),
    ctl_press: Color::new(WHITE, 3),
    ctl_dis: Color::new(WHITE, 4),
    ctl_stroke: Color::new(WHITE, 8),
    strong: Color::new(WHITE, 54),
    subtle: Color::new(WHITE, 8),
    subtle_press: Color::new(WHITE, 4),
    seg_on: Color::new(WHITE, 10),
    field_edit: solid(0x1E1E1E),
    thumb: solid(0x454545),
    accent: solid(0x6CC5DE),
    accent_hover: solid(0x62B3CA),
    accent_press: solid(0x58A1B5),
    on_accent: solid(0x00212B),
    warning: solid(0xFCD34D),
    danger: solid(0xFFA8B1),
    focus: solid(WHITE),
    focus_in: Color::new(BLACK, 70),
    pop_stroke: Color::new(WHITE, 10),
    wheel_back: solid(0x1F1F1F),
    wheel_item: solid(0x333333),
    wheel_hub: solid(0x262626),
    high_contrast: false,
};

pub const LIGHT: Theme = Theme {
    window: solid(0xF3F3F3),
    popup: solid(0xFBFBFB),
    text: Color::new(BLACK, 89),
    text2: Color::new(BLACK, 62),
    disabled: Color::new(BLACK, 36),
    card: Color::new(WHITE, 70),
    card_stroke: Color::new(BLACK, 6),
    divider: Color::new(BLACK, 8),
    ctl: Color::new(WHITE, 70),
    ctl_hover: Color::new(0xF9F9F9, 50),
    ctl_press: Color::new(0xF9F9F9, 30),
    ctl_dis: Color::new(0xF9F9F9, 30),
    ctl_stroke: Color::new(BLACK, 10),
    strong: Color::new(BLACK, 50),
    subtle: Color::new(BLACK, 5),
    subtle_press: Color::new(BLACK, 3),
    seg_on: solid(WHITE),
    field_edit: solid(WHITE),
    thumb: solid(WHITE),
    accent: solid(0x0B5C75),
    accent_hover: solid(0x236C83),
    accent_press: solid(0x3B7C90),
    on_accent: solid(WHITE),
    warning: solid(0x8A5100),
    danger: solid(0xB3261E),
    focus: Color::new(BLACK, 89),
    focus_in: solid(WHITE),
    pop_stroke: Color::new(BLACK, 10),
    wheel_back: solid(0xE2E2E2),
    wheel_item: solid(0xFBFBFB),
    wheel_hub: solid(0xF3F3F3),
    high_contrast: false,
};

impl Theme {
    /// The theme for the setting `theme_mode`; "system" follows Windows, and a contrast theme of Windows wins.
    pub fn of(setting: &str) -> Self {
        if system::high_contrast() {
            let c = |i| solid(system::color(i));
            return Self::high_contrast(&SysColors {
                window: c(COLOR_WINDOW), window_text: c(COLOR_WINDOWTEXT), gray_text: c(COLOR_GRAYTEXT), button_face: c(COLOR_BTNFACE), button_text: c(COLOR_BTNTEXT),
                highlight: c(COLOR_HIGHLIGHT), highlight_text: c(COLOR_HIGHLIGHTTEXT),
            });
        }
        if setting == "dark" || setting != "light" && system::apps_are_dark() { DARK } else { LIGHT }
    }

    /// Title bars and menus of Windows must be dark too.
    pub fn is_dark(&self) -> bool { self.window.over(self.window) & 0xFF < 0x80 }

    pub fn high_contrast(c: &SysColors) -> Self {
        Self {
            window: c.window,
            popup: c.window,
            text: c.window_text,
            text2: c.window_text,
            disabled: c.gray_text,
            card: c.window,
            card_stroke: c.window_text,
            divider: c.window_text,
            ctl: c.button_face,
            ctl_hover: c.button_face,
            ctl_press: c.button_face,
            ctl_dis: c.button_face,
            ctl_stroke: c.button_text,
            strong: c.button_text,
            subtle: c.window,
            subtle_press: c.window,
            seg_on: c.window,
            field_edit: c.window,
            thumb: c.button_face,
            accent: c.highlight,
            accent_hover: c.highlight,
            accent_press: c.highlight,
            on_accent: c.highlight_text,
            warning: c.window_text,
            danger: c.window_text,
            focus: c.window_text,
            focus_in: c.window,
            pop_stroke: c.window_text,
            wheel_back: c.window_text,
            wheel_item: c.window,
            wheel_hub: c.window,
            high_contrast: true,
        }
    }
}
