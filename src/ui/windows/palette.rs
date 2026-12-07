use crate::settings::{Appearance, ColorScheme};
use std::cell::Cell;
use std::fmt::Write;

pub(super) const fn rgb(red: u32, green: u32, blue: u32) -> u32 {
    red | (green << 8) | (blue << 16)
}

pub(super) struct Palette {
    pub chrome: u32,
    pub canvas: u32,
    pub panel: u32,
    pub inspect: u32,
    pub field: u32,
    pub button: u32,
    pub edge: u32,
    pub ink: u32,
    pub muted: u32,
    pub disabled: u32,
    pub accent: u32,
    pub selected: u32,
    pub inactive_selection: u32,
    pub added_ink: u32,
    pub removed_ink: u32,
    pub added_line: u32,
    pub removed_line: u32,
}

pub(super) static DARK: Palette = Palette {
    chrome: rgb(4, 8, 20),
    canvas: rgb(14, 20, 32),
    panel: rgb(23, 29, 42),
    inspect: rgb(32, 38, 52),
    field: rgb(37, 44, 57),
    button: rgb(53, 60, 73),
    edge: rgb(71, 70, 80),
    ink: rgb(238, 231, 223),
    muted: rgb(191, 180, 174),
    disabled: rgb(146, 137, 139),
    accent: rgb(205, 169, 145),
    selected: rgb(120, 96, 88),
    inactive_selection: rgb(68, 58, 58),
    added_ink: rgb(165, 206, 176),
    removed_ink: rgb(227, 170, 165),
    added_line: rgb(41, 63, 56),
    removed_line: rgb(72, 46, 54),
};

pub(super) static LIGHT: Palette = Palette {
    chrome: rgb(238, 241, 244),
    canvas: rgb(252, 251, 249),
    panel: rgb(242, 241, 238),
    inspect: rgb(250, 248, 244),
    field: rgb(255, 255, 255),
    button: rgb(227, 231, 234),
    edge: rgb(180, 189, 197),
    ink: rgb(32, 41, 54),
    muted: rgb(70, 85, 104),
    disabled: rgb(104, 114, 123),
    accent: rgb(25, 87, 134),
    selected: rgb(181, 216, 244),
    inactive_selection: rgb(215, 228, 238),
    added_ink: rgb(36, 94, 54),
    removed_ink: rgb(141, 53, 64),
    added_line: rgb(217, 239, 223),
    removed_line: rgb(248, 220, 224),
};

pub(super) static REPO: Palette = Palette {
    chrome: rgb(9, 23, 45),
    canvas: rgb(14, 33, 59),
    panel: rgb(20, 45, 75),
    inspect: rgb(24, 53, 83),
    field: rgb(25, 57, 84),
    button: rgb(35, 73, 105),
    edge: rgb(63, 100, 130),
    ink: rgb(224, 239, 255),
    muted: rgb(171, 197, 223),
    disabled: rgb(135, 164, 190),
    accent: rgb(116, 205, 255),
    selected: rgb(40, 89, 124),
    inactive_selection: rgb(34, 63, 96),
    added_ink: rgb(169, 227, 180),
    removed_ink: rgb(255, 183, 189),
    added_line: rgb(33, 76, 68),
    removed_line: rgb(87, 53, 68),
};

// Native dialog workers receive their own appearance before Windows starts their message loop.
thread_local! {
    static ACTIVE_PALETTE: Cell<&'static Palette> = const { Cell::new(&DARK) };
    static INTERFACE_POINTS: Cell<i32> = const { Cell::new(9) };
}

pub(super) fn set_drawing_appearance(appearance: &Appearance) {
    ACTIVE_PALETTE.set(match appearance.scheme {
        ColorScheme::Dark => &DARK,
        ColorScheme::Light => &LIGHT,
        ColorScheme::Repo => &REPO,
    });
    INTERFACE_POINTS.set(i32::from(appearance.interface_font.points));
}

pub(super) fn palette() -> &'static Palette {
    ACTIVE_PALETTE.get()
}

pub(super) fn interface_points() -> i32 {
    INTERFACE_POINTS.get()
}

pub(super) fn explorer_theme() -> *const u16 {
    if std::ptr::eq(palette(), &LIGHT) {
        windows_sys::w!("Explorer")
    }
    else {
        windows_sys::w!("DarkMode_Explorer")
    }
}

pub(super) fn rtf_color_table(colors: &[u32]) -> String {
    let mut table = String::from(r"{\colortbl;");
    for &color in colors {
        let [red, green, blue, _] = color.to_le_bytes();
        let _ = write!(table, r"\red{red}\green{green}\blue{blue};");
    }
    table.push('}');
    table
}
