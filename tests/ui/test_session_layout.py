import struct

from harness import *

LOCAL_DIVIDERS = (ID.SIDEBAR_DIVIDER, ID.FILES_DIVIDER, ID.STAGING_DIVIDER)


class Placement(c.Structure):
    _fields_ = [("length", w.UINT), ("flags", w.UINT), ("show", w.UINT),
                ("minimum", w.POINT), ("maximum", w.POINT), ("normal", w.RECT)]


def normal_bounds():
    placement = Placement()
    placement.length = c.sizeof(placement)
    assert u.GetWindowPlacement(main, c.byref(placement))
    rect = placement.normal
    return dict(left=rect.left, top=rect.top, width=rect.right - rect.left, height=rect.bottom - rect.top)


def start_with_icon(repository):
    start_at(repository)
    assert send(main, 0x7F, 0, 0) and send(main, 0x7F, 1, 0), "window icon handles missing"


def icon_frames_are_embedded():
    kernel = c.WinDLL("kernel32", use_last_error=True)
    kernel.LoadLibraryExW.argtypes = [w.LPCWSTR, w.HANDLE, w.DWORD]
    kernel.LoadLibraryExW.restype = w.HMODULE
    kernel.FindResourceW.argtypes = [w.HMODULE, c.c_void_p, c.c_void_p]
    kernel.FindResourceW.restype = w.HANDLE
    kernel.LoadResource.argtypes = [w.HMODULE, w.HANDLE]
    kernel.LoadResource.restype = w.HANDLE
    kernel.LockResource.argtypes = [w.HANDLE]
    kernel.LockResource.restype = c.c_void_p
    kernel.SizeofResource.argtypes = [w.HMODULE, w.HANDLE]
    kernel.FreeLibrary.argtypes = [w.HMODULE]
    module = kernel.LoadLibraryExW(str(EXECUTABLE), None, 2)
    assert module

    def resource(identifier, resource_type):
        handle = kernel.FindResourceW(module, identifier, resource_type)
        assert handle
        data = kernel.LockResource(kernel.LoadResource(module, handle))
        return c.string_at(data, kernel.SizeofResource(module, handle))

    try:
        supplied = (ROOT / "src/ui/repoman.ico").read_bytes()
        group = resource(1, 14)
        frame_count = struct.unpack_from("<H", supplied, 4)[0]
        assert supplied[:6] == group[:6] and frame_count > 1
        for frame in range(frame_count):
            length, offset = struct.unpack_from("<II", supplied, 6 + 16 * frame + 8)
            resource_id = struct.unpack_from("<H", group, 6 + 14 * frame + 12)[0]
            assert resource(resource_id, 3) == supplied[offset:offset + length]
    finally:
        kernel.FreeLibrary(module)


def monitor_work_area():
    info = c.create_string_buffer(40)
    struct.pack_into("<I", info, 0, 40)
    u.MonitorFromWindow.argtypes = [w.HWND, w.DWORD]
    u.MonitorFromWindow.restype = w.HANDLE
    u.GetMonitorInfoW.argtypes = [w.HANDLE, c.c_void_p]
    assert u.GetMonitorInfoW(u.MonitorFromWindow(main, 0), info)
    return struct.unpack_from("<iiii", info, 20)


def body():
    icon_frames_are_embedded()
    repositories = [fixture / name for name in ["First repo", "Second repo", "Third repo"]]
    for repository in repositories:
        git_repository(repository, {"a.txt": "a\n"})

    def legacy_workspace(name, members, selection):
        return {"name": name, "repositories": [{"root": str(member), "kind": "Git"} for member in members],
                "ssh_keys": [str(fixture / (name + ".key"))], "active_repository": str(selection)}

    legacy = {"active_workspace": 1, "workspaces": [
        legacy_workspace("A", repositories[:2], repositories[1]), legacy_workspace("B", repositories, repositories[2])],
        "ssh_keys": [str(fixture / "global.key")], "repository_ssh_keys": {str(repositories[2]): [str(fixture / "repo.key")]}}
    library.write_text(json.dumps(legacy), encoding="utf8")
    start_with_icon(repositories[2])
    wait(lambda: session.is_file() and "active_workspace" not in saved_library(), "migration")
    del legacy["active_workspace"]
    for workspace in legacy["workspaces"]:
        del workspace["active_repository"]
    assert saved_library() == legacy, saved_library()
    library_stamp = library.stat().st_mtime_ns
    assert saved_session()["active_workspace"] == "B"
    assert saved_session()["active_repositories"] == {"A": str(repositories[1]), "B": str(repositories[2])}

    assert u.SetWindowPos(main, None, 43, 51, min(1500, u.GetSystemMetrics(0) - 65), min(850, u.GetSystemMetrics(1) - 100), 0x14)
    expected_window = normal_bounds()
    for divider, horizontal in [(ID.SIDEBAR_DIVIDER, False), (ID.FILES_DIVIDER, False), (ID.STAGING_DIVIDER, True)]:
        drag(divider, horizontal)
    expected_local = {divider: bounds(divider) for divider in LOCAL_DIVIDERS}
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: u.IsWindowVisible(control(ID.INSPECTOR_DIVIDER)), "history divider")
    drag(ID.INSPECTOR_DIVIDER, True)
    expected_history = bounds(ID.INSPECTOR_DIVIDER)
    for selector, index, repository in [(ID.WORKSPACE, 0, repositories[1]), (ID.REPOSITORIES, 0, repositories[0]),
                                        (ID.WORKSPACE, 1, repositories[2]), (ID.REPOSITORIES, 1, repositories[1])]:
        choose(selector, index)
        ready(repository.name)
    u.ShowWindow(main, 3)
    assert u.IsZoomed(main)
    close()
    first = saved_session()
    assert first["active_workspace"] == "B"
    assert first["active_repositories"] == {"A": str(repositories[0]), "B": str(repositories[1])}
    assert first["window"] == dict(expected_window, maximized=True), (first["window"], expected_window)
    defaults = dict(sidebar_width=None, files_percent=43, history_percent=49, unstaged_percent=50)
    assert all(first["panes"][key] != default for key, default in defaults.items()), first
    assert library.stat().st_mtime_ns == library_stamp

    start_with_icon(repositories[1])
    assert u.IsZoomed(main)
    u.ShowWindow(main, 9)
    assert normal_bounds() == expected_window
    wait(lambda: {divider: bounds(divider) for divider in LOCAL_DIVIDERS} == expected_local, "all local panes restored")
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: u.IsWindowVisible(control(ID.INSPECTOR_DIVIDER)) and bounds(ID.INSPECTOR_DIVIDER) == expected_history, "history pane restored")
    choose(ID.WORKSPACE, 0)
    ready(repositories[0].name)
    u.ShowWindow(main, 3)
    u.ShowWindow(main, 6)
    assert u.IsIconic(main)
    close()
    assert saved_session()["window"] == dict(expected_window, maximized=True)

    start_with_icon(repositories[0])
    assert u.IsZoomed(main)
    u.ShowWindow(main, 9)
    u.SetWindowPos(main, None, 56, 63, expected_window["width"], expected_window["height"], 0x14)
    final_window = normal_bounds()
    close()
    assert saved_session()["window"] == dict(final_window, maximized=False)
    assert library.stat().st_mtime_ns == library_stamp

    stale = saved_session()
    stale["window"].update(left=-60000, top=-60000)
    stale["panes"]["history_percent"] = 2147483647
    stale["active_repositories"]["A"] = "missing repo"
    session.write_text(json.dumps(stale), encoding="utf8")
    start_with_icon(repositories[0])
    window = w.RECT()
    assert u.GetWindowRect(main, c.byref(window))
    left, top, right, bottom = monitor_work_area()
    assert left <= window.left < window.right <= right and top <= window.top < window.bottom <= bottom
    close()
    assert saved_session()["panes"]["history_percent"] == 82
    assert saved_session()["active_repositories"]["A"] == str(repositories[0])

    session.write_text("{", encoding="utf8")
    start_with_icon(repositories[0])
    wait(lambda: "session.json" in status(), "session warning on invalid JSON")
    close()
    assert library.stat().st_mtime_ns == library_stamp


test(body)
