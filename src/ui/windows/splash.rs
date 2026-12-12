use super::*;
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use windows_sys::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
};

const SPLASH_PROPERTY: *const u16 = w!("RepoMan.StartupSplash");
const ARTWORK_SCALE: i32 = 2;
const DISMISS_TIMER: usize = 1;
const DISPLAY_MILLISECONDS: u32 = 3_000;
const VERSION_RIGHT_MARGIN_PIXELS: i32 = 12;
const VERSION_BOTTOM_MARGIN_PIXELS: i32 = 10;
const VERSION_FONT_PIXELS: i32 = 16;

unsafe fn with_physical_pixels<T>(action: impl FnOnce() -> T) -> T {
    let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE);
    let result = action();
    if !previous.is_null() {
        SetThreadDpiAwarenessContext(previous);
    }
    result
}

pub(super) unsafe fn show(owner: HWND) {
    let instance = GetModuleHandleW(null());
    let resource = FindResourceW(instance, w!("SPLASH_ART"), RT_BITMAP);
    if resource.is_null() {
        return;
    }
    let artwork = LockResource(LoadResource(instance, resource)) as *const BITMAPINFOHEADER;
    let Some(header) = artwork.as_ref()
    else {
        return;
    };
    // A 24-bit BI_RGB resource has its pixels directly after the DIB header.
    if header.biSize != size_of::<BITMAPINFOHEADER>() as u32
        || header.biBitCount != 24
        || header.biCompression != BI_RGB
        || header.biClrUsed != 0
        || header.biWidth <= 0
        || header.biHeight <= 0
    {
        return;
    }
    let handle = with_physical_pixels(|| {
        CreateDialogParamW(
            instance,
            w!("SPLASH"),
            owner,
            Some(splash_proc),
            artwork as isize,
        )
    });
    if handle.is_null() {
        return;
    }
    if SetPropW(owner, SPLASH_PROPERTY, handle) == 0
        || SetTimer(handle, DISMISS_TIMER, DISPLAY_MILLISECONDS, None) == 0
    {
        DestroyWindow(handle);
        return;
    }
    let disable_transitions: BOOL = 1;
    DwmSetWindowAttribute(
        handle,
        DWMWA_TRANSITIONS_FORCEDISABLED as u32,
        (&disable_transitions as *const BOOL).cast(),
        size_of::<BOOL>() as u32,
    );
    center_on_owner(owner);
    SetWindowPos(
        handle,
        HWND_TOP,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
    UpdateWindow(handle);
}

pub(super) unsafe fn center_on_owner(owner: HWND) {
    let handle = GetPropW(owner, SPLASH_PROPERTY);
    if handle.is_null() || IsIconic(owner) != 0 {
        return;
    }
    with_physical_pixels(|| position_over_owner(handle, owner));
}

unsafe fn position_over_owner(handle: HWND, owner: HWND) {
    let mut bounds: RECT = zeroed();
    if GetWindowRect(owner, &mut bounds) == 0 {
        return;
    }
    let artwork = &*(GetWindowLongPtrW(handle, GWLP_USERDATA) as *const BITMAPINFOHEADER);
    let owner_width = bounds.right - bounds.left;
    let owner_height = bounds.bottom - bounds.top;
    let width = artwork.biWidth * ARTWORK_SCALE;
    let height = artwork.biHeight * ARTWORK_SCALE;
    SetWindowPos(
        handle,
        null_mut(),
        bounds.left + (owner_width - width) / 2,
        bounds.top + (owner_height - height) / 2,
        width,
        height,
        SWP_NOACTIVATE | SWP_NOZORDER,
    );
}

fn is_mouse_button_press(message: u32) -> bool {
    matches!(
        message,
        WM_LBUTTONDOWN
            | WM_RBUTTONDOWN
            | WM_MBUTTONDOWN
            | WM_XBUTTONDOWN
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONDBLCLK
            | WM_MBUTTONDBLCLK
            | WM_XBUTTONDBLCLK
            | WM_NCLBUTTONDOWN
            | WM_NCRBUTTONDOWN
            | WM_NCMBUTTONDOWN
            | WM_NCXBUTTONDOWN
            | WM_NCLBUTTONDBLCLK
            | WM_NCRBUTTONDBLCLK
            | WM_NCMBUTTONDBLCLK
            | WM_NCXBUTTONDBLCLK
    )
}

pub(super) unsafe fn dismiss_on_owner_click(owner: HWND, message: &MSG) {
    if is_mouse_button_press(message.message) {
        let splash = GetPropW(owner, SPLASH_PROPERTY);
        if !splash.is_null() && (message.hwnd == owner || IsChild(owner, message.hwnd) != 0) {
            DestroyWindow(splash);
        }
    }
}

unsafe extern "system" fn splash_proc(
    window: HWND,
    message: u32,
    parameter: WPARAM,
    data: LPARAM,
) -> isize {
    match message {
        WM_TIMER if parameter == DISMISS_TIMER => {
            DestroyWindow(window);
            1
        }
        message if is_mouse_button_press(message) => {
            DestroyWindow(window);
            1
        }
        WM_DESTROY => {
            RemovePropW(GetWindow(window, GW_OWNER), SPLASH_PROPERTY);
            0
        }
        WM_INITDIALOG => {
            SetWindowLongPtrW(window, GWLP_USERDATA, data);
            SetWindowTextW(
                window,
                wide(concat!("RepoMan ", env!("REPOMAN_BUILD_VERSION"))).as_ptr(),
            );
            1
        }
        WM_ERASEBKGND => 1,
        WM_PAINT | WM_PRINTCLIENT => {
            let mut paint: PAINTSTRUCT = zeroed();
            let dc = if message == WM_PAINT {
                BeginPaint(window, &mut paint)
            }
            else {
                parameter as HDC
            };
            let artwork = GetWindowLongPtrW(window, GWLP_USERDATA) as *const BITMAPINFOHEADER;
            if let Some(header) = artwork.as_ref() {
                let mut area: RECT = zeroed();
                GetClientRect(window, &mut area);
                SetStretchBltMode(dc, COLORONCOLOR);
                StretchDIBits(
                    dc,
                    0,
                    0,
                    area.right,
                    area.bottom,
                    0,
                    0,
                    header.biWidth,
                    header.biHeight,
                    artwork.add(1).cast(),
                    artwork.cast(),
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
                area.right -= VERSION_RIGHT_MARGIN_PIXELS;
                area.bottom -= VERSION_BOTTOM_MARGIN_PIXELS;
                area.top = area.bottom - VERSION_FONT_PIXELS * 3 / 2;
                let font = fonts::pixel_font("Consolas", VERSION_FONT_PIXELS);
                let mut shadow = area;
                OffsetRect(&mut shadow, 1, 1);
                let version = env!("REPOMAN_BUILD_VERSION");
                label(dc, font, DARK.chrome, version, shadow, DT_RIGHT);
                label(dc, font, DARK.ink, version, area, DT_RIGHT);
                DeleteObject(font);
            }
            if message == WM_PAINT {
                EndPaint(window, &paint);
            }
            1
        }
        _ => 0,
    }
}
