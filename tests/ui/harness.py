import ctypes as c
import json
import msvcrt
import os
import re
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import time
import zlib
from contextlib import contextmanager
from ctypes import wintypes as w
from pathlib import Path
from types import SimpleNamespace

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
ROOT = Path(__file__).resolve().parents[2]
TESTS = Path(__file__).resolve().parent
SCRATCH = ROOT / ".temp"
SHOTS = SCRATCH / "ui-tests"
EXECUTABLE = Path(os.environ.get("REPOMAN_EXE") or ROOT / ".temp/target-test/release/repoman.exe")
WAIT_SECONDS = 10


def rust_constants():
    found = {}
    for path in sorted((ROOT / "src/ui").rglob("*.rs")):
        for name, value in re.findall(r"const ([A-Z][A-Z0-9_]*): i32 = (\d+);", path.read_text(encoding="utf-8")):
            found.setdefault(name, int(value))
    return SimpleNamespace(**found)


def context_commands():
    source = (ROOT / "src/ui/controls.rs").read_text(encoding="utf-8")
    body = re.search(r"pub enum ContextCommand \{(.*?)\n\}", source, re.S).group(1)
    body = re.sub(r"//[^\n]*", "", body)
    names = [entry.strip() for entry in body.split(",") if entry.strip()]
    first, start = names[0].split("=")
    ids = {first.strip(): int(start)}
    for offset, name in enumerate(names[1:], 1):
        ids[name] = int(start) + offset
    return SimpleNamespace(**ids)


ID = rust_constants()
MENU = context_commands()
VK = SimpleNamespace(BACK=0x08, TAB=0x09, RETURN=0x0D, SHIFT=0x10, CONTROL=0x11, ESCAPE=0x1B, SPACE=0x20, END=0x23, HOME=0x24,
                     LEFT=0x25, UP=0x26, RIGHT=0x27, DOWN=0x28, DELETE=0x2E, F5=0x74, A=0x41, C=0x43, MENU=0x12, COMMA=0xBC)
IDOK, IDCANCEL, IDYES, IDNO = 1, 2, 6, 7

SHOTS.mkdir(parents=True, exist_ok=True)
fixture = Path(tempfile.mkdtemp(dir=SCRATCH, prefix="workflow-"))
tools = fixture / "tools"
tools.mkdir()
profile = fixture / "profile/RepoMan"
profile.mkdir(parents=True)
library = profile / "workspaces.json"
session = profile / "session.json"
git = fixture / "Git project"
svn = fixture / "SVN café"
store = fixture / "store"
env = dict(os.environ, APPDATA=str(fixture / "profile"), GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL="NUL",
           TEMP=str(fixture), TMP=str(fixture), PATH=str(tools) + os.pathsep + os.environ["PATH"])

u = c.WinDLL("user32", use_last_error=True)
k = c.WinDLL("kernel32", use_last_error=True)
gdi = c.WinDLL("gdi32")
enum_proc = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
for function, arguments, result in [
    (u.GetDlgItem, [w.HWND, c.c_int], w.HWND),
    (u.SendMessageW, [w.HWND, w.UINT, w.WPARAM, w.LPARAM], w.LPARAM),
    (u.PostMessageW, [w.HWND, w.UINT, w.WPARAM, w.LPARAM], w.BOOL),
    (u.IsWindowEnabled, [w.HWND], w.BOOL),
    (u.IsWindowVisible, [w.HWND], w.BOOL),
    (u.IsWindow, [w.HWND], w.BOOL),
    (u.GetWindowTextW, [w.HWND, w.LPWSTR, c.c_int], c.c_int),
    (u.GetClassNameW, [w.HWND, w.LPWSTR, c.c_int], c.c_int),
    (u.GetWindowThreadProcessId, [w.HWND, c.POINTER(w.DWORD)], w.DWORD),
    (u.AttachThreadInput, [w.DWORD, w.DWORD, w.BOOL], w.BOOL),
    (u.GetFocus, [], w.HWND),
    (u.EnumWindows, [enum_proc, w.LPARAM], w.BOOL),
    (u.EnumChildWindows, [w.HWND, enum_proc, w.LPARAM], w.BOOL),
    (u.GetMenu, [w.HWND], w.HMENU),
    (u.GetMenuState, [w.HMENU, w.UINT, w.UINT], w.UINT),
    (u.GetMenuItemID, [w.HMENU, c.c_int], w.UINT),
    (u.GetMenuItemCount, [w.HMENU], c.c_int),
    (u.GetMenuStringW, [w.HMENU, w.UINT, w.LPWSTR, c.c_int, w.UINT], c.c_int),
    (u.GetMenuItemRect, [w.HWND, w.HMENU, w.UINT, c.POINTER(w.RECT)], w.BOOL),
    (u.GetWindowRect, [w.HWND, c.POINTER(w.RECT)], w.BOOL),
    (u.GetClientRect, [w.HWND, c.POINTER(w.RECT)], w.BOOL),
    (u.ScreenToClient, [w.HWND, c.POINTER(w.POINT)], w.BOOL),
    (u.ClientToScreen, [w.HWND, c.POINTER(w.POINT)], w.BOOL),
    (u.GetParent, [w.HWND], w.HWND),
    (u.GetAncestor, [w.HWND, w.UINT], w.HWND),
    (u.GetDC, [w.HWND], w.HDC),
    (u.ReleaseDC, [w.HWND, w.HDC], c.c_int),
    (u.PrintWindow, [w.HWND, w.HDC, w.UINT], w.BOOL),
    (u.SetWindowPos, [w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT], w.BOOL),
    (u.GetWindowLongW, [w.HWND, c.c_int], w.LONG),
    (u.GetCursorPos, [c.POINTER(w.POINT)], w.BOOL),
    (u.WindowFromPoint, [w.POINT], w.HWND),
    (u.OpenClipboard, [w.HWND], w.BOOL),
    (u.GetClipboardData, [w.UINT], c.c_void_p),
    (u.SetClipboardData, [w.UINT, c.c_void_p], c.c_void_p),
    (k.GlobalLock, [c.c_void_p], c.c_void_p),
    (k.GlobalUnlock, [c.c_void_p], w.BOOL),
    (k.GlobalAlloc, [w.UINT, c.c_size_t], c.c_void_p),
    (k.OpenProcess, [w.DWORD, w.BOOL, w.DWORD], c.c_void_p),
    (k.CloseHandle, [c.c_void_p], w.BOOL),
    (k.VirtualAllocEx, [c.c_void_p, c.c_void_p, c.c_size_t, w.DWORD, w.DWORD], c.c_void_p),
    (k.VirtualFreeEx, [c.c_void_p, c.c_void_p, c.c_size_t, w.DWORD], w.BOOL),
    (k.ReadProcessMemory, [c.c_void_p, c.c_void_p, c.c_void_p, c.c_size_t, c.c_void_p], w.BOOL),
    (k.WriteProcessMemory, [c.c_void_p, c.c_void_p, c.c_void_p, c.c_size_t, c.c_void_p], w.BOOL),
    (gdi.CreateCompatibleDC, [w.HDC], w.HDC),
    (gdi.CreateCompatibleBitmap, [w.HDC, c.c_int, c.c_int], w.HBITMAP),
    (gdi.SelectObject, [w.HDC, w.HGDIOBJ], w.HGDIOBJ),
    (gdi.DeleteObject, [w.HGDIOBJ], w.BOOL),
    (gdi.DeleteDC, [w.HDC], w.BOOL),
    (gdi.GetDIBits, [w.HDC, w.HBITMAP, w.UINT, w.UINT, c.c_void_p, c.c_void_p, w.UINT], c.c_int),
    (gdi.GetPixel, [w.HDC, c.c_int, c.c_int], w.DWORD),
]:
    function.argtypes = arguments
    function.restype = result
u.SetProcessDPIAware()
send = u.SendMessageW
post = u.PostMessageW

TESTS_NEEDING_REAL_INPUT = {"test_patches", "test_repository_drop"}
TEST_DESKTOP = None
if os.environ.get("REPOMAN_VISIBLE_TESTS") != "1" and Path(sys.argv[0]).stem not in TESTS_NEEDING_REAL_INPUT:
    u.CreateDesktopW.restype = w.HANDLE
    u.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, c.c_void_p, w.DWORD, w.DWORD, c.c_void_p]
    u.SetThreadDesktop.argtypes = [w.HANDLE]
    TEST_DESKTOP = f"RepoManTests{os.getpid()}"
    desktop_handle = u.CreateDesktopW(TEST_DESKTOP, None, None, 0, 0x10000000, None)
    if not desktop_handle or not u.SetThreadDesktop(desktop_handle):
        raise OSError(c.get_last_error(), "could not switch to the hidden test desktop")


class StartupInfo(c.Structure):
    _fields_ = [("cb", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR), ("x", w.DWORD), ("y", w.DWORD),
                ("width", w.DWORD), ("height", w.DWORD), ("columns", w.DWORD), ("rows", w.DWORD), ("fill", w.DWORD), ("flags", w.DWORD),
                ("show", w.WORD), ("reserved_size", w.WORD), ("reserved_data", c.c_void_p), ("input", w.HANDLE), ("output", w.HANDLE),
                ("error", w.HANDLE)]


class ProcessInformation(c.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("process_id", w.DWORD), ("thread_id", w.DWORD)]


k.CreateProcessW.argtypes = [w.LPCWSTR, w.LPWSTR, c.c_void_p, c.c_void_p, w.BOOL, w.DWORD, c.c_void_p, w.LPCWSTR,
                             c.POINTER(StartupInfo), c.POINTER(ProcessInformation)]
k.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
k.WaitForSingleObject.restype = w.DWORD
k.GetExitCodeProcess.argtypes = [w.HANDLE, c.POINTER(w.DWORD)]
k.TerminateProcess.argtypes = [w.HANDLE, w.UINT]


class DesktopProcess:
    def __init__(self, arguments, environment, output_handle=None):
        startup = StartupInfo(cb=c.sizeof(StartupInfo), desktop=TEST_DESKTOP)
        if output_handle is not None:
            startup.flags, startup.output, startup.error = 0x100, output_handle, output_handle
        information = ProcessInformation()
        block = "".join(f"{name}={value}\0" for name, value in sorted(environment.items(), key=lambda item: item[0].upper())) + "\0"
        command_line = c.create_unicode_buffer(subprocess.list2cmdline(map(str, arguments)))
        flags = 0x400 | (0x08000000 if output_handle is not None else 0)
        if not k.CreateProcessW(None, command_line, None, None, output_handle is not None, flags, c.create_unicode_buffer(block), str(fixture),
                                c.byref(startup), c.byref(information)):
            raise OSError(c.get_last_error(), f"could not start {arguments}")
        k.CloseHandle(information.thread)
        self.handle = information.process
        self.pid = information.process_id
        self.returncode = None

    def poll(self):
        if self.returncode is None and k.WaitForSingleObject(self.handle, 0) == 0:
            code = w.DWORD()
            k.GetExitCodeProcess(self.handle, c.byref(code))
            self.returncode = code.value
        return self.returncode

    def wait(self, timeout=None):
        if k.WaitForSingleObject(self.handle, 0xFFFFFFFF if timeout is None else int(timeout * 1000)) != 0:
            raise subprocess.TimeoutExpired(str(self.pid), timeout)
        return self.poll()

    def kill(self):
        if self.poll() is None:
            k.TerminateProcess(self.handle, 1)


def start_process(executable, environment):
    if TEST_DESKTOP is None:
        return subprocess.Popen([executable], env=environment)
    return DesktopProcess([executable], environment)


def run_on_test_desktop(*args):
    if TEST_DESKTOP is None:
        return run(*args)
    output_path = fixture / f"desktop-output-{time.monotonic_ns()}.txt"
    with open(output_path, "wb") as output:
        handle = msvcrt.get_osfhandle(output.fileno())
        os.set_handle_inheritable(handle, True)
        process = DesktopProcess(args, env, handle)
        process.wait(60)
    text = output_path.read_bytes().decode("utf8", "replace").strip()
    if process.returncode:
        raise RuntimeError(f"{args} {text!r}")
    return text


class LiveWindow:
    handle = None

    @property
    def _as_parameter_(self):
        return self.handle

    def __eq__(self, other):
        return self.handle == (other.handle if isinstance(other, LiveWindow) else other)

    def __hash__(self):
        return hash(self.handle)

    def __bool__(self):
        return bool(self.handle)


main = LiveWindow()
app = None


def child(parent, id):
    return u.GetDlgItem(parent, id)


def control(id):
    return child(main, id)


def run(*args, cwd=None, check=True):
    process = subprocess.run(args, cwd=cwd or fixture, env=env, capture_output=True)
    if check and process.returncode:
        raise RuntimeError(f"{args} {process.stdout!r} {process.stderr!r}")
    return process.stdout.decode("utf8", "replace").strip()


def read(*args, cwd=None):
    return run("git", *args, cwd=cwd or git, check=False)


def g(*args, cwd=None):
    return run("git", *args, cwd=cwd or git)


def s(*args, cwd=None):
    return run("svn", *args, cwd=cwd or svn)


def write(path, content):
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    Path(path).write_text(content, encoding="utf-8")


def write_private_key_fixture(path):
    write(path, "Test identity path only\n")
    run("icacls", str(path), "/inheritance:r", "/grant:r", run("whoami") + ":F")


def git_repository(folder, files=None, message="first", branch="main"):
    folder.mkdir(parents=True, exist_ok=True)
    run("git", "init", "-q", "-b", branch, cwd=folder)
    run("git", "config", "user.name", "Test", cwd=folder)
    run("git", "config", "user.email", "test@example.invalid", cwd=folder)
    if files is not None:
        git_commit(folder, message, files)
    return folder


def git_commit(folder, message, files=None):
    for path, content in (files or {}).items():
        write(folder / path, content)
    run("git", "add", "-A", cwd=folder)
    run("git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-q", "--allow-empty", "-m", message, cwd=folder)
    return run("git", "rev-parse", "HEAD", cwd=folder)


def svn_repository(folder=None, files=None, message="initial"):
    folder = folder or svn
    if not store.exists():
        run("svnadmin", "create", str(store))
    run("svn", "checkout", "-q", store.as_uri(), str(folder))
    if files:
        for path, content in files.items():
            write(folder / path, content)
        run("svn", "add", "-q", "--force", ".", cwd=folder)
        run("svn", "commit", "-qm", message, cwd=folder)
    return folder


def workspaces(*groups):
    entries = []
    for group in groups:
        name, repositories = group[0], group[1]
        entries.append({"name": name, "repositories": [{"kind": "Svn" if (Path(path) / ".svn").exists() else "Git", "root": str(path)} for path in repositories]})
    library.write_text(json.dumps({"workspaces": entries}), encoding="utf8")


def text(hwnd):
    buffer = c.create_unicode_buffer(750000)
    send(hwnd, 13, len(buffer), c.addressof(buffer))
    return buffer.value


def set_text(hwnd, value):
    buffer = c.create_unicode_buffer(value)
    assert send(hwnd, 12, 0, c.addressof(buffer))
    if main and u.GetParent(hwnd) == main.handle:
        post(main, 0x111, u.GetWindowLongW(hwnd, -12) | (0x300 << 16), hwnd)


def title(hwnd):
    buffer = c.create_unicode_buffer(1024)
    u.GetWindowTextW(hwnd, buffer, len(buffer))
    return buffer.value


def class_name(hwnd):
    buffer = c.create_unicode_buffer(100)
    u.GetClassNameW(hwnd, buffer, 100)
    return buffer.value


def descendants(parent):
    found = []

    @enum_proc
    def accept(hwnd, _):
        found.append(hwnd)
        return True
    u.EnumChildWindows(parent, accept, 0)
    return found


def windows():
    found = []
    if app is None:
        return found

    @enum_proc
    def accept(hwnd, _):
        process_id = w.DWORD()
        u.GetWindowThreadProcessId(hwnd, c.byref(process_id))
        if process_id.value == app.pid and u.IsWindowVisible(hwnd):
            found.append((hwnd, title(hwnd)))
        return True
    u.EnumWindows(accept, 0)
    return found


def describe_windows():
    return [(caption, [title(control)[:120] for control in descendants(hwnd)]) for hwnd, caption in windows()]


def wait(test, description, seconds=WAIT_SECONDS):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            result = test()
        except (FileNotFoundError, PermissionError, json.JSONDecodeError):
            result = None
        if result:
            return result
        time.sleep(0.015)
    status = label(ID.STATUS) if main and u.IsWindow(main) else None
    raise AssertionError(f"Timed out: {description}, process={app.poll() if app else None}, status={status}, windows={describe_windows()}")


def label(id):
    return text(control(id))


def enable(id):
    return bool(u.IsWindowEnabled(control(id)))


def visible(id):
    return bool(u.IsWindowVisible(control(id)))


def status():
    return label(ID.STATUS)


def notice():
    return status().split("|")[-1].strip()


def settled():
    wait(lambda: "Ready" in status() and enable(ID.REFRESH), "repository ready")


def ready(name, changes=None):
    wait(lambda: label(ID.TITLE) == name and enable(ID.REFRESH) and (changes is None or label(ID.LOCAL_PAGE) == f"Local Changes ({changes})"), f"{name}, {changes} changes")


def command(id):
    post(main, 0x111, id, 0)


def press(id):
    wait(lambda: visible(id) and enable(id), f"button {id} available")
    post(control(id), 0xF5, 0, 0)


def menu_enabled(id):
    return not (u.GetMenuState(u.GetMenu(main), id, 0) & 3)


def menu_checked(id):
    return bool(u.GetMenuState(u.GetMenu(main), id, 0) & 8)


def dialog(prefix):
    return wait(lambda: next((hwnd for hwnd, caption in windows() if caption.startswith(prefix) and hwnd != main.handle), None), "dialog " + prefix)


def open_dialog(button, caption):
    settled()
    press(button)
    return dialog(caption)


def answer(box, button=IDOK):
    post(box, 0x111, button, 0)
    wait(lambda: not u.IsWindow(box), "dialog closed with " + str(button))


def combo_items(box, id):
    handle = child(box, id)
    items = []
    for index in range(send(handle, 0x146, 0, 0)):
        buffer = c.create_unicode_buffer(256)
        send(handle, 0x148, index, c.addressof(buffer))
        items.append(buffer.value)
    return items, send(handle, 0x147, 0, 0)


def choose_combo(box, id, index):
    send(child(box, id), 0x14E, index, 0)
    post(box, 0x111, id | (1 << 16), child(box, id))


def checked(box, id):
    return send(child(box, id), 0xF0, 0, 0) == 1


def set_checked(box, id, value):
    send(child(box, id), 0xF1, 1 if value else 0, 0)
    post(box, 0x111, id, child(box, id))


def edit(id, caption, value):
    wait(lambda: menu_enabled(id), "menu ready for " + caption)
    command(id)
    box = dialog(caption)
    set_text(child(box, 301), str(value))
    post(box, 0x111, IDOK, 0)
    wait(lambda: not u.IsWindow(box), "save " + caption)


def confirm(caption=None, answer=IDOK, value=None):
    def find():
        return next((hwnd for hwnd, name in windows() if hwnd != main.handle and (name == caption if caption else child(hwnd, 6) and child(hwnd, 7))), None)
    box = wait(find, "confirmation or input " + str(caption))
    if value is not None:
        set_text(child(box, 301), value)
    post(box, 0x111, answer, 0)
    wait(lambda: not u.IsWindow(box), "close dialog")


def prompt_box():
    return next((hwnd for hwnd, caption in windows() if caption == "repoman" and hwnd != main.handle), None)


def file_dialog(caption, path):
    box = dialog(caption)
    name = wait(lambda: next((h for h in descendants(box) if class_name(h) == "Edit" and class_name(u.GetParent(h)) == "ComboBox"), None), "file name box")
    time.sleep(0.3)
    set_text(name, str(path))
    post(box, 0x111, IDOK, 0)
    wait(lambda: not u.IsWindow(box), "close " + caption)


def choose(id, index):
    send(control(id), 0x14E if id == ID.WORKSPACE else 0x186, index, 0)
    post(main, 0x111, id | (1 << 16), control(id))


def count(id=ID.CHANGES):
    return send(control(id), 0x1004, 0, 0)


def selected_count(id=ID.CHANGES):
    return send(control(id), 0x1032, 0, 0)


def focused_row(id):
    return send(control(id), 0x100C, -1 & 0xFFFFFFFFFFFFFFFF, 0x1)


def selected_row(id):
    return send(control(id), 0x100C, -1 & 0xFFFFFFFFFFFFFFFF, 0x2)


def key(hwnd, code):
    post(hwnd, 0x100, code, 1)
    post(hwnd, 0x101, code, 0xC0000001)


@contextmanager
def held(*modifiers):
    threads = k.GetCurrentThreadId(), u.GetWindowThreadProcessId(main, None)
    assert u.AttachThreadInput(*threads, True)
    state = (c.c_ubyte * 256)()
    try:
        for modifier in modifiers:
            state[modifier] = 0x80
        assert u.SetKeyboardState(state)
        yield
    finally:
        u.SetKeyboardState((c.c_ubyte * 256)())
        u.AttachThreadInput(*threads, False)


def select(row, id=ID.CHANGES):
    hwnd = control(id)
    send(main, 0x28, hwnd, 1)
    for code in [VK.HOME] + [VK.DOWN] * row:
        send(hwnd, 0x100, code, 1)
        send(hwnd, 0x101, code, 0xC0000001)
    post(main, 0, 0, 0)
    wait(lambda: selected_row(id) == row, f"select row {row} of {id}")


def focus_row(row, id=ID.REFS):
    hwnd = control(id)
    for attempt in range(8):
        settled()
        send(main, 0x28, hwnd, 1)
        for code in [VK.HOME] + [VK.DOWN] * row:
            key(hwnd, code)
        time.sleep(0.8)
        if focused_row(id) == row:
            break
    assert focused_row(id) == row, f"row {row} of {id} focused"
    settled()


def key_on_row(row, code, id=ID.REFS):
    focus_row(row, id)
    key(control(id), code)
    time.sleep(0.4)


def chosen(row, id=ID.CHANGES):
    select(row, id)
    wait(lambda: "Ready" in status(), "settled after selection")
    return label(ID.DIFF_LABEL).replace("\\", "/")


def paths(id=ID.CHANGES):
    return [chosen(row, id).split("·")[-1].strip() for row in range(count(id))]


def selection_with(diff_label, id=ID.CHANGES):
    for row in range(count(id)):
        select(row, id)
        time.sleep(0.035)
        if diff_label in label(ID.DIFF_LABEL):
            return
    raise AssertionError(f"Could not select {diff_label!r}; last {label(ID.DIFF_LABEL)!r}")


def select_all(id):
    settled()
    select(0, id)
    command(ID.SELECT_ALL_CHANGES)
    wait(lambda: selected_count(id) == count(id), "select all")
    time.sleep(0.5)
    settled()


def popup():
    return next((hwnd for hwnd, _ in windows() if class_name(hwnd) == "#32768"), None)


def menu_entries(window):
    handle = send(window, 0x1E1, 0, 0)
    entries = {}
    for position in range(u.GetMenuItemCount(handle)):
        buffer = c.create_unicode_buffer(256)
        u.GetMenuStringW(handle, position, buffer, 256, 0x400)
        entries[u.GetMenuItemID(handle, position)] = (position, buffer.value)
    return window, handle, entries


def menu_at(id, mouse=False):
    if mouse:
        post(control(id), 0x204, 2, 12 | (8 << 16))
        post(control(id), 0x205, 0, 12 | (8 << 16))
    else:
        post(main, 0x7B, control(id), -1)
    return menu_entries(wait(popup, "context menu"))


def context_command(id, command_id):
    post(main, 0x7B, control(id), -1)
    wait(popup, "context menu")
    post(main, 0x111, command_id, 0)
    dismiss_menu()


def labels(menu):
    return {id: name for id, (_, name) in menu[2].items() if name}


def click(menu, id):
    window, handle, entries = menu
    assert id in entries, (id, entries, status())
    wait(lambda: not (u.GetMenuState(handle, id, 0) & 3), f"menu command {id} enabled")
    for attempt in range(6):
        if not popup():
            return
        send(window, 0x1E5, entries[id][0], 0)
        key(window, VK.RETURN)
        deadline = time.time() + 1.5
        while popup() and time.time() < deadline:
            time.sleep(0.1)
    wait(lambda: not popup(), "menu item clicked")


def dismiss_menu():
    window = popup()
    if window:
        key(window, VK.ESCAPE)
    wait(lambda: not popup(), "menu dismissed")


def edit_url(label, caption):
    settled()
    menu = menu_at(ID.SIDEBAR_TITLE, mouse=True)
    assert labels(menu)[MENU.RemoteEditUrl] == label, labels(menu)
    click(menu, MENU.RemoteEditUrl)
    return dialog(caption)


def file_menu(path, id=ID.CHANGES):
    settled()
    names = paths(id)
    assert path in names, (path, names, status())
    chosen(names.index(path), id)
    return menu_at(id)


def reference_rows():
    return count(ID.REFS)


def filter_references(name):
    settled()
    set_text(control(ID.REF_FILTER), name)
    wait(lambda: reference_rows() >= 2, "references filtered to " + name)


def branch_menu(name, row=1):
    filter_references(name)
    time.sleep(0.5)
    focus_row(row)
    wait(lambda: selected_row(ID.REFS) == row, "branch row selected")
    time.sleep(0.3)
    settled()
    return menu_at(ID.REFS)


def tag_menu(name):
    filter_references(name)
    for row in reversed(range(1, reference_rows())):
        try:
            menu = branch_menu(name, row)
        except AssertionError:
            continue
        if MENU.TagPush in menu[2]:
            return menu
        dismiss_menu()
    raise AssertionError(f"no tag row for {name}")


class RemoteMemory:
    def __init__(self, size):
        self.size = size

    def __enter__(self):
        self.process = k.OpenProcess(0x0008 | 0x0010 | 0x0020, False, app.pid)
        self.address = k.VirtualAllocEx(self.process, None, self.size, 0x3000, 0x04)
        return self

    def write(self, value):
        k.WriteProcessMemory(self.process, self.address, c.byref(value), c.sizeof(value), None)

    def read(self, value):
        k.ReadProcessMemory(self.process, self.address, c.byref(value), c.sizeof(value), None)
        return value

    def __exit__(self, *error):
        k.VirtualFreeEx(self.process, self.address, 0, 0x8000)
        k.CloseHandle(self.process)


def set_item_state(id, row, state, mask):
    with RemoteMemory(96) as memory:
        item = (c.c_uint32 * 24)()
        item[3], item[4] = state, mask
        memory.write(item)
        send(control(id), 0x102B, row, memory.address)


def select_row_now(row, id=ID.REFS):
    set_item_state(id, -1, 0, 0x3)
    set_item_state(id, row, 0x3, 0x3)


def top_row(id=ID.REFS):
    return send(control(id), 0x1027, 0, 0)


def row_rect(row, id=ID.REFS):
    with RemoteMemory(16) as memory:
        bounds = w.RECT(0, 0, 0, 0)
        memory.write(bounds)
        send(control(id), 0x100E, row, memory.address)
        return memory.read(bounds)


def double_click_row(row, id=ID.REFS, x=40):
    bounds = row_rect(row, id)
    point = ((bounds.top + bounds.bottom) // 2 << 16) | (bounds.left + x)
    for message in (0x201, 0x202, 0x203, 0x202):
        post(control(id), message, 1 if message != 0x202 else 0, point)


def diff_text():
    return label(ID.DIFF).replace("\r\n", "\n").replace("\r", "\n")


def diff_lines():
    return diff_text().split("\n")


def line_of(needle):
    return next(index for index, line in enumerate(diff_lines()) if line == needle)


def select_lines(first, last):
    diff = control(ID.DIFF)
    send(diff, 0xB1, send(diff, 0xBB, first, 0), send(diff, 0xBB, last + 1, 0))
    post(diff, 0x101, VK.SHIFT, 0xC0000001)


def line_point(line):
    diff = control(ID.DIFF)
    with RemoteMemory(8) as memory:
        point = (c.c_int32 * 2)()
        send(diff, 0xD6, memory.address, send(diff, 0xBB, line, 0))
        memory.read(point)
    screen = w.POINT(point[0] + 20, point[1] + 5)
    u.ClientToScreen(diff, c.byref(screen))
    return screen


def diff_menu_at_line(line):
    point = line_point(line)
    send(control(ID.DIFF), 0xB1, 0, 0)
    post(main, 0x7B, control(ID.DIFF), (point.x & 0xFFFF) | ((point.y & 0xFFFF) << 16))
    return menu_entries(wait(popup, "diff context menu"))


def unified_diff():
    if visible(ID.SPLIT_NEW):
        command(ID.DIFF_MODE)
        wait(lambda: not visible(ID.SPLIT_NEW), "unified diff")


def bounds(id):
    r = w.RECT()
    assert u.GetWindowRect(control(id), c.byref(r))
    return (r.left, r.top, r.right, r.bottom)


def drag(id, horizontal, distance=83):
    hwnd = control(id)
    axis = 1 if horizontal else 0
    before = bounds(id)[axis]
    send(hwnd, 0x201, 1, 1 | (1 << 16))
    send(hwnd, 0x200, 1, distance << (16 if horizontal else 0))
    assert u.GetWindowLongW(main.handle, -20) & 0x02000000, "the window paints composited while dragging"
    send(hwnd, 0x202, 0, 0)
    assert not u.GetWindowLongW(main.handle, -20) & 0x02000000, "composited painting ends with the drag"
    wait(lambda: abs(bounds(id)[axis] - before) > 7, f"divider {id} moved")


def clipboard():
    for attempt in range(50):
        if u.OpenClipboard(None):
            break
        time.sleep(0.02)
    handle = None
    try:
        handle = u.GetClipboardData(13)
        return c.wstring_at(k.GlobalLock(handle)) if handle else None
    finally:
        if handle:
            k.GlobalUnlock(handle)
        u.CloseClipboard()


def set_clipboard(value):
    data = (value or "").encode("utf-16-le") + b"\0\0"
    memory = k.GlobalAlloc(2, len(data))
    c.memmove(k.GlobalLock(memory), data, len(data))
    k.GlobalUnlock(memory)
    while not u.OpenClipboard(None):
        time.sleep(0.02)
    u.EmptyClipboard()
    u.SetClipboardData(13, memory)
    u.CloseClipboard()


def capture(hwnd):
    area = w.RECT()
    u.GetWindowRect(hwnd, c.byref(area))
    width, height = area.right - area.left, area.bottom - area.top
    screen = u.GetDC(None)
    memory = gdi.CreateCompatibleDC(screen)
    bitmap = gdi.CreateCompatibleBitmap(screen, width, height)
    gdi.SelectObject(memory, bitmap)
    u.PrintWindow(hwnd, memory, 2)
    header = (c.c_uint32 * 10)(40, width, (-height) & 0xFFFFFFFF, 1 | (32 << 16), 0, 0, 0, 0, 0, 0)
    pixels = c.create_string_buffer(width * height * 4)
    gdi.GetDIBits(memory, bitmap, 0, height, pixels, header, 0)
    gdi.DeleteObject(bitmap)
    gdi.DeleteDC(memory)
    u.ReleaseDC(None, screen)
    return area, width, height, pixels.raw


def pixel(image, x, y):
    _, width, _, pixels = image
    offset = (y * width + x) * 4
    return pixels[offset + 2], pixels[offset + 1], pixels[offset]


def painted_capture(hwnd):
    for attempt in range(40):
        image = capture(hwnd)
        samples = [image[3][offset:offset + 3] for offset in range(0, len(image[3]), 4 * 509)]
        if samples.count(b"\0\0\0") * 2 < len(samples):
            return image
        time.sleep(0.025)
    return image


def shot(hwnd, name, crop_ids=None):
    area, width, height, pixels = painted_capture(hwnd)
    left, top, right, bottom = 0, 0, width, height
    if crop_ids:
        rects = [w.RECT() for _ in crop_ids]
        for rectangle, id in zip(rects, crop_ids):
            u.GetWindowRect(child(hwnd, id), c.byref(rectangle))
        left = min(r.left for r in rects) - area.left
        top = min(r.top for r in rects) - area.top
        right = max(r.right for r in rects) - area.left
        bottom = max(r.bottom for r in rects) - area.top
    raw = bytearray()
    for y in range(top, bottom):
        raw.append(0)
        row = pixels[(y * width + left) * 4:(y * width + right) * 4]
        for x in range(0, len(row), 4):
            raw += bytes((row[x + 2], row[x + 1], row[x]))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    path = SHOTS / name
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", right - left, bottom - top, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(bytes(raw))) + chunk(b"IEND", b""))
    return path


def rgb(red, green, blue):
    return red | (green << 8) | (blue << 16)


def client_pixel(hwnd, x, y, image=None):
    image = image or capture(u.GetAncestor(hwnd, 2))
    origin = w.POINT(x, y)
    u.ClientToScreen(hwnd, c.byref(origin))
    red, green, blue = pixel(image, origin.x - image[0].left, origin.y - image[0].top)
    return rgb(red, green, blue)


def row_color(id, expected):
    hwnd = control(id)
    image = capture(main.handle)
    return any(client_pixel(hwnd, x, y, image) == expected for x in range(3, 55, 2) for y in range(2, 31, 2))


def child_area(image, hwnd, inner=None):
    window_area = image[0]
    area = w.RECT()
    u.GetWindowRect(hwnd, c.byref(area))
    left, top = area.left - window_area.left, area.top - window_area.top
    if inner is None:
        return left, top, left + area.right - area.left, top + area.bottom - area.top
    return left + inner.left, top + inner.top, left + inner.right, top + inner.bottom


def tab_area(image, index):
    strip = control(ID.REPOSITORIES)
    item = w.RECT()
    assert send(strip, 0x198, index, c.addressof(item)) != -1
    return child_area(image, strip, item)


def pixels_in(image, area):
    left, top, right, bottom = area
    return [pixel(image, x, y) for y in range(top, bottom) for x in range(left, right)]


def build_tool(name, output=None):
    source = TESTS / "tools" / name
    target = tools / ((output or source.stem) + ".exe")
    if source.suffix == ".rs":
        run("rustc", "-O", str(source), "-o", str(target))
    else:
        compiler = Path(os.environ["WINDIR"]) / "Microsoft.NET/Framework64/v4.0.30319/csc.exe"
        run(str(compiler), "/nologo", "/r:System.Windows.Forms.dll", "/r:System.Drawing.dll", "/out:" + str(target), str(source))
    return target


def gate_status():
    env.update(TAB_TEST_DIR=str(fixture), TAB_TEST_GIT=shutil.which("git", path=os.environ["PATH"]))
    build_tool("status_gate.rs", "git")


def hold_status(name):
    (fixture / ("entered-" + name)).unlink(missing_ok=True)
    (fixture / ("hold-" + name)).touch()


def status_entered(name):
    wait(lambda: (fixture / ("entered-" + name)).exists(), "status gate " + name)


def release_status(name):
    (fixture / ("hold-" + name)).unlink(missing_ok=True)


def fake_ssh(git_root=None, svn_root=None):
    build_tool("ssh_probe.rs", "ssh")
    log = fixture / "ssh.log"
    env.update(REPOMAN_TEST_SSH_LOG=str(log), REPOMAN_TEST_GIT_ROOT=str(git_root or fixture / "git server"),
               REPOMAN_TEST_SVN_ROOT=str(svn_root or fixture))
    return log


def drop_files(target, offset, *paths):
    driver = tools / "drag_driver.exe"
    if not driver.exists():
        build_tool("drag_driver.cs")
    window_bounds, target_bounds, point = w.RECT(), w.RECT(), w.POINT()
    u.GetWindowRect(main, c.byref(window_bounds))
    u.GetWindowRect(target, c.byref(target_bounds))
    try:
        for attempt in range(5):
            u.GetCursorPos(c.byref(point))
            u.SetWindowPos(main, -1, point.x - (target_bounds.left - window_bounds.left) - offset[0],
                           point.y - (target_bounds.top - window_bounds.top) - offset[1], 0, 0, 0x11)
            time.sleep(0.2)
            if u.WindowFromPoint(point) != target:
                continue
            result = subprocess.run([driver, str(target), *map(str, paths)], env=env, cwd=fixture, capture_output=True, timeout=8)
            if result.returncode == 0:
                return
            if result.returncode not in (3, 4):
                raise AssertionError((result.stdout, result.stderr))
        raise AssertionError("the drag never reached the target window")
    finally:
        u.SetWindowPos(main, -2, window_bounds.left, window_bounds.top, 0, 0, 0x11)


GATES = fixture / "gates"
GATE_FUNCTION = """
fn gate(name: &str) {
    let Some(directory) = std::env::var_os("REPOMAN_TEST_GATE").map(std::path::PathBuf::from) else {
        return;
    };
    let file = directory.join(name);
    if file.exists() {
        std::fs::write(directory.join(format!("{name}.entered")), []).unwrap();
        while file.exists() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
}
"""
FAIL_WHEN = 'if std::env::var_os("REPOMAN_TEST_GATE").map(std::path::PathBuf::from).is_some_and(|directory| directory.join("fail-{name}").is_file()) {{ return Err("Injected {name} failure".into()); }}'
GATE_POINTS = [
    ("src/settings.rs", "pub fn open(", 'crate::gate("load");'),
    ("src/settings.rs", "pub fn save(", 'crate::gate("save");' + FAIL_WHEN.format(name="save").replace("Injected save failure", "Test write failure")),
    ("src/settings.rs", "pub fn validate_keys(", 'crate::gate("keys");'),
    ("src/ui/working_files.rs", "pub fn build(", 'crate::gate("list");'),
    ("src/vcs/history.rs", "let detached_head = current_branch_index.is_none()", 'crate::gate(&format!("log-{}", repository.name()));' + FAIL_WHEN.format(name="log")),
    ("src/vcs/git.rs", "fn status(", 'crate::gate(&format!("scan-{}", repository.name()));' + FAIL_WHEN.format(name="status")),
    ("src/vcs/git.rs", "fn diff(", 'crate::gate(&format!("diff-{}", repository.name()));' + FAIL_WHEN.format(name="diff")),
    ("src/vcs/git.rs", "fn apply(", 'crate::gate(&format!("write-{}", repository.name()));'),
]


def gated_build():
    checkout = SCRATCH / "gated-source"
    target = SCRATCH / "target-gated"
    shutil.rmtree(checkout, ignore_errors=True)
    shutil.copytree(ROOT / "src", checkout / "src")
    for name in ["Cargo.toml", "Cargo.lock", "build.rs", "packaging/macos.rs"]:
        (checkout / name).parent.mkdir(exist_ok=True)
        shutil.copyfile(ROOT / name, checkout / name)
    with (checkout / "src/main.rs").open("a", encoding="utf-8") as file:
        file.write(GATE_FUNCTION)
    for path, signature, code in GATE_POINTS:
        source = checkout / path
        content = source.read_text(encoding="utf-8")
        assert content.count(signature) == 1, f"gate point {signature} not found once in {path}"
        offset = content.index("{", content.index(signature)) + 1 if signature.endswith("(") else content.index(signature)
        source.write_text(content[:offset] + "\n" + code + "\n" + content[offset:], encoding="utf-8")
    build_environment = dict(env, CARGO_TARGET_DIR=str(target), TEMP=os.environ["TEMP"], TMP=os.environ["TMP"])
    build = subprocess.run(["cargo", "build", "--release", "--locked"], cwd=checkout, env=build_environment, capture_output=True)
    assert build.returncode == 0, build.stderr.decode(errors="replace")[-3000:]
    GATES.mkdir(exist_ok=True)
    env["REPOMAN_TEST_GATE"] = str(GATES)
    return target / "release/repoman.exe"


def hold(name):
    (GATES / (name + ".entered")).unlink(missing_ok=True)
    (GATES / name).touch()


def entered(name):
    wait(lambda: (GATES / (name + ".entered")).is_file(), "worker reached " + name)


def release(name):
    (GATES / name).unlink(missing_ok=True)


def release_all():
    if GATES.exists():
        for gate in GATES.iterdir():
            gate.unlink()


def reported(*words):
    wait(lambda: all(word in status() for word in words), f"status shows {words}")


def responsive():
    result = c.c_size_t()
    started = time.monotonic()
    u.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(c.c_size_t)]
    assert u.SendMessageTimeoutW(main, 0, 0, 0, 2, 500, c.byref(result)), "the UI thread stopped pumping messages"
    return (time.monotonic() - started) * 1000


def launch(executable=None):
    global app
    app = start_process(executable or EXECUTABLE, env)
    main.handle = wait(lambda: next((hwnd for hwnd, caption in windows() if caption == "repoman" and child(hwnd, ID.CHANGES)), None), "main window")
    return app


def start_at(repository=None, executable=None):
    launch(executable)
    if repository is not None:
        ready(Path(repository).name)
    wait(lambda: not any(caption.startswith("repoman ") for _, caption in windows()), "splash dismissed")


def app_process():
    return app


def close():
    post(main, 0x10, 0, 0)
    app.wait(timeout=10)


def saved_library():
    return json.loads(library.read_text(encoding="utf8"))


def saved_session():
    return json.loads(session.read_text(encoding="utf8"))


def remove_fixture():
    assert fixture.resolve().parent == SCRATCH.resolve() and fixture.name.startswith("workflow-")
    for attempt in range(40):
        try:
            shutil.rmtree(fixture, onerror=lambda function, path, error: (os.chmod(path, stat.S_IWRITE), function(path)))
            return
        except OSError:
            time.sleep(0.25)


cleanups = []


class Skip(Exception):
    pass


def test(body):
    saved_clipboard = clipboard()
    try:
        try:
            body()
        except Skip as reason:
            print(f"SKIP {reason}", flush=True)
            return
        if app and app.poll() is None:
            close()
        print("PASS", flush=True)
    finally:
        release_all()
        if app and app.poll() is None:
            app.kill()
            app.wait()
        for cleanup in cleanups:
            cleanup()
        set_clipboard(saved_clipboard)
        if "--keep" in sys.argv:
            print("Fixture", fixture, flush=True)
        else:
            remove_fixture()
