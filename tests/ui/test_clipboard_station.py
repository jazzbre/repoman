from harness import *

deps = EXECUTABLE.parent / "deps"


def build_copier():
    native = (ROOT / "src/ui/windows/context.rs").read_text(encoding="utf-8")
    copier = "pub fn copy_text" + native.split("pub fn copy_text", 1)[1].split("pub fn paste_text(", 1)[0]
    source = fixture / "copier.rs"
    source.write_text(r'''use windows_sys::Win32::{Foundation::*,System::{DataExchange::*,Memory::*,Ole::CF_UNICODETEXT}};
fn wide(text:&str)->Vec<u16>{text.encode_utf16().chain(Some(0)).collect()}
''' + copier + r'''#[no_mangle] pub extern "C" fn verify(owner:usize)->bool{
copy_text(owner,"first.txt\r\nfolder/č.txt").is_ok()
}''', encoding="utf-8")
    library_path = fixture / "copier.dll"
    links = [argument for output in (deps.parent / "build").glob("windows_x86_64_msvc-*/output") for line in output.read_text().splitlines()
             if "rustc-link-search=" in line for argument in ["-L", line.split("rustc-link-search=", 1)[-1]]]
    errors = []
    for rlib in deps.glob("libwindows_sys-*.rlib"):
        result = subprocess.run(["rustc", "--edition=2021", "--crate-type=cdylib", str(source), "--extern", f"windows_sys={rlib}", "-L", f"dependency={deps}",
                                 *links, "-o", str(library_path)], cwd=fixture, env=env, capture_output=True)
        if result.returncode == 0:
            return library_path
        errors.append(result.stderr.decode(errors="replace")[:1500])
    raise AssertionError(f"could not build the clipboard helper from {deps}: {errors}")


def object_name(handle):
    buffer = c.create_unicode_buffer(256)
    assert u.GetUserObjectInformationW(handle, 2, buffer, c.sizeof(buffer), None)
    return buffer.value


def body():
    library_path = build_copier()
    u.CreateWindowStationW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, c.c_void_p]
    u.CreateWindowStationW.restype = u.GetProcessWindowStation.restype = w.HANDLE
    u.GetUserObjectInformationW.argtypes = [w.HANDLE, c.c_int, c.c_void_p, w.DWORD, c.POINTER(w.DWORD)]
    u.SetProcessWindowStation.argtypes = [w.HANDLE]
    u.CreateDesktopW.argtypes = [w.LPCWSTR, c.c_void_p, c.c_void_p, w.DWORD, w.DWORD, c.c_void_p]
    u.CreateDesktopW.restype = w.HANDLE
    u.SetThreadDesktop.argtypes = [w.HANDLE]
    u.CreateWindowExW.argtypes = [w.DWORD, w.LPCWSTR, w.LPCWSTR, w.DWORD, c.c_int, c.c_int, c.c_int, c.c_int, w.HWND, w.HMENU, w.HINSTANCE, c.c_void_p]
    u.CreateWindowExW.restype = w.HWND
    original = object_name(u.GetProcessWindowStation())
    station = u.CreateWindowStationW(None, 0, 0xF037F, None)
    assert object_name(station) != original and object_name(station).casefold() != "winsta0" and u.SetProcessWindowStation(station)
    desktop = u.CreateDesktopW("PrivateCopyTest", None, None, 0, 0xF01FF, None)
    assert desktop and u.SetThreadDesktop(desktop)
    owner = u.CreateWindowExW(0, "STATIC", "Clipboard test", 0, 0, 0, 0, 0, -3, None, None, None)
    assert owner and u.CountClipboardFormats() == 0
    copier = c.CDLL(str(library_path))
    copier.verify.argtypes = [w.HWND]
    copier.verify.restype = c.c_bool
    assert copier.verify(owner)
    assert clipboard() == "first.txt\r\nfolder/č.txt"
    assert u.OpenClipboard(None)
    u.EmptyClipboard()
    u.CloseClipboard()
    k.FreeLibrary.argtypes = [w.HMODULE]
    k.FreeLibrary(copier._handle)


saved_clipboard = clipboard()
try:
    body()
    print("PASS", flush=True)
finally:
    remove_fixture()
