from harness import *

u.GetWindow.argtypes = [w.HWND, w.UINT]
u.GetWindow.restype = w.HWND
u.GetPropW.argtypes = [w.HWND, w.LPCWSTR]
u.GetPropW.restype = w.HANDLE


class GuiInfo(c.Structure):
    _fields_ = [("size", w.DWORD), ("flags", w.DWORD)] + [(name, w.HWND) for name in ("active", "focus", "capture", "menu", "move", "caret")] + [("rect", w.RECT)]


u.GetGUIThreadInfo.argtypes = [w.DWORD, c.POINTER(GuiInfo)]


def windows_of(process):
    found = {}

    @enum_proc
    def collect(hwnd, _):
        process_id = w.DWORD()
        u.GetWindowThreadProcessId(hwnd, c.byref(process_id))
        if process_id.value == process.pid and u.IsWindowVisible(hwnd):
            found[title(hwnd)] = hwnd
        return True
    u.EnumWindows(collect, 0)
    return found


def until(condition, timeout=1.5):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = condition()
        if value:
            return value
        time.sleep(.005)
    raise AssertionError("timed out waiting for " + str(condition))


def rect(hwnd):
    box = w.RECT()
    assert u.GetWindowRect(hwnd, c.byref(box))
    return box


def centered(window, splash):
    a, b = rect(window), rect(splash)
    return abs(a.left + a.right - b.left - b.right) <= 1 and abs(a.top + a.bottom - b.top - b.bottom) <= 1


def check_order(window, splash):
    assert u.GetWindow(splash, 4) == window, "the splash is owned by the main window"
    assert not (u.GetWindowLongW(splash, -20) & 8), "the splash is not globally topmost"
    item = u.GetWindow(window, 3)
    while item and item != splash:
        item = u.GetWindow(item, 3)
    assert item == splash, "the splash sits above the main window"
    assert centered(window, splash), "the splash is centered"
    info = GuiInfo()
    info.size = c.sizeof(info)
    assert u.GetGUIThreadInfo(u.GetWindowThreadProcessId(window, None), c.byref(info)) and info.active != splash and info.focus != splash


def launch_with_splash():
    folder = Path(tempfile.mkdtemp(dir=fixture))
    environment = dict(os.environ, APPDATA=str(folder), TEMP=str(folder), TMP=str(folder))
    process = subprocess.Popen([EXECUTABLE], env=environment)

    def startup():
        found = windows_of(process)
        window = found.get("RepoMan")
        splash = next((hwnd for name, hwnd in found.items() if name.startswith("RepoMan ")), None)
        if window and splash and u.IsWindowVisible(child(window, ID.STATUS)) and u.IsWindowEnabled(child(window, ID.ADD_REPO)):
            return window, splash
    try:
        window, splash = until(startup, 10)
        check_order(window, splash)
    except BaseException:
        process.kill()
        process.wait()
        raise
    return process, window, splash


def close_process(process, window):
    if process.poll() is None:
        post(window, 0x10, 0, 0)
        try:
            process.wait(3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
            raise
    assert process.returncode == 0


def splash_times_out_and_follows_the_window():
    process, window, splash = launch_with_splash()
    try:
        shown = time.monotonic()
        assert u.IsWindowEnabled(window)
        original = rect(window)
        assert u.SetWindowPos(window, None, original.left + 9, original.top + 6, original.right - original.left - 20, original.bottom - original.top - 15, 0x14)
        until(lambda: centered(window, splash))
        assert post(window, 0x200, 0, 0) and post(window, 0x20A, 120 << 16, 0)
        time.sleep(.45)
        assert u.IsWindowVisible(splash), "moving and scrolling do not dismiss the splash"
        until(lambda: not u.IsWindow(splash), 4)
        elapsed = time.monotonic() - shown
        assert 2.45 < elapsed < 3.6 and not u.GetPropW(window, "RepoMan.StartupSplash"), elapsed
    finally:
        close_process(process, window)


def every_mouse_button_dismisses_it():
    for destination in ("splash", "main", "child"):
        for button, down, parameter in (("left", 0x201, 1), ("middle", 0x207, 16), ("right", 0x204, 2), ("X1", 0x20B, 1 << 16), ("X2", 0x20B, 2 << 16)):
            process, window, splash = launch_with_splash()
            try:
                target = {"splash": splash, "main": window, "child": child(window, ID.ADD_REPO)}[destination]
                if destination == "child":
                    button_rect, artwork = rect(target), rect(splash)
                    assert not (artwork.left <= (button_rect.left + button_rect.right) // 2 < artwork.right and artwork.top <= (button_rect.top + button_rect.bottom) // 2 < artwork.bottom)
                assert post(target, down, parameter, 0x00050005)
                if destination != "splash":
                    assert post(target, down + 1, parameter & 0xFFFF0000, 0x00050005)
                until(lambda: not u.IsWindow(splash), .65)
                assert not u.GetPropW(window, "RepoMan.StartupSplash")
                if destination == "child" and button == "left":
                    modal = until(lambda: windows_of(process).get("Add local repository"))
                    assert post(modal, 0x111, IDCANCEL, 0)
                    until(lambda: not u.IsWindow(modal))
            finally:
                close_process(process, window)


def other_windows_and_close():
    process, window, splash = launch_with_splash()
    try:
        second, other, other_splash = launch_with_splash()
        try:
            assert post(other, 0xA7, 1, 0) and post(other, 0xA8, 1, 0)
            until(lambda: not u.IsWindow(other_splash), .65)
            assert u.IsWindowVisible(splash), "a click in another window keeps the first splash"
        finally:
            close_process(second, other)
        post(window, 0x10, 0, 0)
        process.wait(2)
        assert not u.IsWindow(splash)
    finally:
        close_process(process, window)


def body():
    splash_times_out_and_follows_the_window()
    every_mouse_button_dismisses_it()
    other_windows_and_close()


test(body)
