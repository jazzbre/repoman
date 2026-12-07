use super::*;

pub(super) const MAXIMIZED_PROPERTY: *const u16 = w!("RepoMan.LastMaximized");

pub(super) unsafe fn minimum_window_size(window: HWND) -> Option<POINT> {
    let mut bounds = rect(0, 0, 525, 305);
    (MapDialogRect(window, &mut bounds) != 0).then_some(POINT {
        x: bounds.right,
        y: bounds.bottom,
    })
}

unsafe fn window_placement(window: HWND) -> Option<WINDOWPLACEMENT> {
    let mut placement: WINDOWPLACEMENT = zeroed();
    placement.length = size_of::<WINDOWPLACEMENT>() as u32;
    (GetWindowPlacement(window, &mut placement) != 0).then_some(placement)
}

unsafe fn restore_window(window: HWND, saved: SavedWindow) {
    if saved.width <= 0 || saved.height <= 0 {
        return;
    }
    let requested = rect(
        saved.left,
        saved.top,
        saved.left.saturating_add(saved.width),
        saved.top.saturating_add(saved.height),
    );
    let mut monitor: MONITORINFO = zeroed();
    monitor.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(
        MonitorFromRect(&requested, MONITOR_DEFAULTTONEAREST),
        &mut monitor,
    ) == 0
    {
        return;
    }
    let work_width = monitor.rcWork.right - monitor.rcWork.left;
    let work_height = monitor.rcWork.bottom - monitor.rcWork.top;
    if work_width <= 0 || work_height <= 0 {
        return;
    }
    let minimum = minimum_window_size(window).unwrap_or(POINT { x: 1, y: 1 });
    let width = saved.width.clamp(minimum.x.min(work_width), work_width);
    let height = saved.height.clamp(minimum.y.min(work_height), work_height);
    // WINDOWPLACEMENT uses workspace coordinates, which exclude a top or left taskbar.
    let origin = monitor.rcMonitor;
    let left = saved
        .left
        .clamp(origin.left, origin.left + work_width - width);
    let top = saved
        .top
        .clamp(origin.top, origin.top + work_height - height);
    let Some(mut placement) = window_placement(window) else {
        return;
    };
    placement.flags = 0;
    placement.rcNormalPosition = rect(left, top, left + width, top + height);
    placement.ptMaxPosition = POINT { x: -1, y: -1 };
    placement.showCmd = if saved.maximized {
        SW_SHOWMAXIMIZED
    }
    else {
        SW_SHOWNORMAL
    } as u32;
    SetWindowPlacement(window, &placement);
}

impl Window {
    pub fn session_layout(&self) -> SessionLayout {
        let window = unsafe {
            window_placement(self.handle).map(|placement| {
                let bounds = placement.rcNormalPosition;
                let maximized = if IsIconic(self.handle) != 0 {
                    !GetPropW(self.handle, MAXIMIZED_PROPERTY).is_null()
                }
                else {
                    IsZoomed(self.handle) != 0
                };
                SavedWindow {
                    left: bounds.left,
                    top: bounds.top,
                    width: bounds.right - bounds.left,
                    height: bounds.bottom - bounds.top,
                    maximized,
                }
            })
        };
        SessionLayout {
            window,
            panes: self.surface.borrow().panes,
        }
    }

    pub fn restore_session_layout(&self, saved: SessionLayout, startup: SessionLayout) {
        let current = self.session_layout();
        if current.panes == startup.panes {
            self.surface.borrow_mut().panes = PaneDividers {
                sidebar_width: saved.panes.sidebar_width.map(|width| width.max(145)),
                files_percent: saved.panes.files_percent.clamp(16, 82),
                history_percent: saved.panes.history_percent.clamp(16, 82),
                unstaged_percent: saved.panes.unstaged_percent.clamp(16, 82),
            };
        }
        if current.window == startup.window && unsafe { IsIconic(self.handle) == 0 } {
            if let Some(window) = saved.window {
                unsafe { restore_window(self.handle, window) };
            }
        }
        self.layout();
    }
}
