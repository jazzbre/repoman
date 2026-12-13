use crate::settings::{Appearance, ColorScheme};
use std::cell::Cell;
use std::fmt::Write;

pub(super) use crate::ui::palette::*;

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
