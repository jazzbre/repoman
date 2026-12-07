use super::*;
use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
use workspace::units;

const SPLASH_PROPERTY: *const u16 = w!("RepoMan.StartupSplash");
const DISMISS_TIMER: usize = 1;
const DISPLAY_MILLISECONDS: u32 = 3_000;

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
    let handle = CreateDialogParamW(
        instance,
        w!("SPLASH"),
        owner,
        Some(splash_proc),
        artwork as isize,
    );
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
    let mut bounds: RECT = zeroed();
    if GetWindowRect(owner, &mut bounds) == 0 {
        return;
    }
    let artwork = &*(GetWindowLongPtrW(handle, GWLP_USERDATA) as *const BITMAPINFOHEADER);
    let owner_width = bounds.right - bounds.left;
    let owner_height = bounds.bottom - bounds.top;
    let width = units(owner, artwork.biWidth)
        .min(owner_width)
        .min(owner_height * artwork.biWidth / artwork.biHeight);
    let height = width * artwork.biHeight / artwork.biWidth;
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
                let margin = units(window, 12);
                area.right -= margin;
                area.bottom -= margin;
                area.top = area.bottom - units(window, 20);
                let font = SendMessageW(window, WM_GETFONT, 0, 0) as HFONT;
                let mut shadow = area;
                OffsetRect(&mut shadow, units(window, 1), units(window, 1));
                let version = env!("REPOMAN_BUILD_VERSION");
                label(dc, font, rgb(9, 12, 19), version, shadow, DT_RIGHT);
                label(dc, font, rgb(236, 229, 213), version, area, DT_RIGHT);
            }
            if message == WM_PAINT {
                EndPaint(window, &paint);
            }
            1
        }
        _ => 0,
    }
}
