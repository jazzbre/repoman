use super::*;
use windows_sys::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};

fn description(family: &str, height: i32, weight: i32) -> LOGFONTW {
    let mut font: LOGFONTW = unsafe { zeroed() };
    font.lfHeight = height;
    font.lfWeight = weight;
    font.lfCharSet = DEFAULT_CHARSET;
    font.lfQuality = CLEARTYPE_QUALITY;
    for (field, unit) in font.lfFaceName[..31].iter_mut().zip(family.encode_utf16()) {
        *field = unit;
    }
    font
}

fn height(points: u16, dpi: u32) -> i32 {
    -((i32::from(points) * dpi as i32 + 36) / 72)
}

pub(super) fn pixel_font(family: &str, pixels: i32) -> HFONT {
    unsafe { CreateFontIndirectW(&description(family, -pixels, 400)) }
}

pub(super) fn dialog_font(choice: &FontChoice) -> HFONT {
    unsafe {
        CreateFontIndirectW(&description(
            &choice.family,
            height(choice.points, GetDpiForSystem()),
            400,
        ))
    }
}

pub(super) struct Fonts {
    pub normal: HFONT,
    pub bold: HFONT,
    pub small: HFONT,
    pub mono: HFONT,
    pub icon: HFONT,
    pub small_icon: HFONT,
    pub code_character_width: i32,
}

impl Fonts {
    pub unsafe fn new(window: HWND, appearance: &Appearance) -> Self {
        let dpi = GetDpiForWindow(window).max(96);
        let interface = &appearance.interface_font;
        let code = &appearance.diff_font;
        let normal_height = height(interface.points, dpi);
        let font = |family: &str, height, weight| {
            CreateFontIndirectW(&description(family, height, weight))
        };
        let mono = font(&code.family, height(code.points, dpi), 400);
        let dc = GetDC(window);
        let previous = SelectObject(dc, mono);
        let mut metrics: TEXTMETRICW = zeroed();
        GetTextMetricsW(dc, &mut metrics);
        SelectObject(dc, previous);
        ReleaseDC(window, dc);
        Self {
            normal: font(&interface.family, normal_height, 400),
            bold: font(&interface.family, normal_height, 600),
            small: font(&interface.family, normal_height * 9 / 10, 400),
            icon: font("Segoe MDL2 Assets", normal_height * 4 / 3, 400),
            small_icon: font("Segoe MDL2 Assets", normal_height * 5 / 6, 400),
            mono,
            code_character_width: metrics.tmAveCharWidth.max(1),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in [self.normal, self.small, self.bold, self.mono, self.icon, self.small_icon] {
            unsafe { DeleteObject(font) };
        }
    }
}

unsafe extern "system" fn font_dialog(
    window: HWND,
    message: u32,
    _: WPARAM,
    data: LPARAM,
) -> usize {
    if message == WM_INITDIALOG {
        let picker = &*(data as *const CHOOSEFONTW);
        let title = if picker.lCustData == DIFF_FONT as isize {
            w!("Diff font and size")
        }
        else {
            w!("Interface font and size")
        };
        SetWindowTextW(window, title);
        dialog::apply(window);
        for id in [0x470, 0x471, 0x472, 0x474] {
            SetWindowTheme(GetDlgItem(window, id), explorer_theme(), null());
        }
        // RepoMan supplies its own bold headings and uses regular text for rows.
        EnableWindow(GetDlgItem(window, 0x471), 0);
    }
    0
}

pub fn choose_font(control: i32, appearance: Appearance) -> Result<Option<FontChoice>, String> {
    set_drawing_appearance(&appearance);
    let current = if control == INTERFACE_FONT {
        &appearance.interface_font
    }
    else {
        &appearance.diff_font
    };
    unsafe {
        let mut font = description(
            &current.family,
            height(current.points, GetDpiForSystem()),
            400,
        );
        let mut picker: CHOOSEFONTW = zeroed();
        picker.lStructSize = size_of::<CHOOSEFONTW>() as u32;
        picker.lpLogFont = &mut font;
        picker.Flags = CF_INITTOLOGFONTSTRUCT
            | CF_SCREENFONTS
            | CF_FORCEFONTEXIST
            | CF_SCALABLEONLY
            | CF_NOVERTFONTS
            | CF_LIMITSIZE
            | CF_NOSCRIPTSEL
            | CF_ENABLEHOOK;
        picker.lpfnHook = Some(font_dialog);
        picker.lCustData = control as isize;
        picker.nSizeMin = FontChoice::MIN_POINTS.into();
        picker.nSizeMax = if control == DIFF_FONT {
            picker.Flags |= CF_FIXEDPITCHONLY;
            FontChoice::MAX_DIFF_POINTS.into()
        }
        else {
            FontChoice::MAX_INTERFACE_POINTS.into()
        };
        if ChooseFontW(&mut picker) == 0 {
            let error = CommDlgExtendedError();
            if error != 0 {
                return Err(format!("Could not open the font picker ({error:#x})."));
            }
            return Ok(None);
        }
        let end = font
            .lfFaceName
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(font.lfFaceName.len());
        Ok(Some(FontChoice {
            family: String::from_utf16_lossy(&font.lfFaceName[..end]),
            points: ((picker.iPointSize + 5) / 10) as u16,
        }))
    }
}
