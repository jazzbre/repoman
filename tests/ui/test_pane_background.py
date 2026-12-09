from harness import *

CANVAS = (14, 20, 32)
INSPECT = (32, 38, 52)
WORKING = (ID.CHANGES, ID.STAGED, ID.SPLIT_OLD, ID.SPLIT_NEW)
atlas = fixture / "Atlas"
u.RedrawWindow.argtypes = [w.HWND, c.c_void_p, c.c_void_p, w.UINT]


def sample(id, x_fraction=.5, y_fraction=.75):
    hwnd = control(id)
    assert u.IsWindowVisible(hwnd), id
    area = w.RECT()
    u.GetClientRect(hwnd, c.byref(area))
    dc = u.GetDC(hwnd)
    try:
        color = gdi.GetPixel(dc, int(area.right * x_fraction), int(area.bottom * y_fraction))
        assert color != 0xFFFFFFFF, (id, area.right, area.bottom)
        return tuple((color >> offset) & 255 for offset in (0, 8, 16))
    finally:
        u.ReleaseDC(hwnd, dc)


def inspect(state, ids, enabled, colors):
    u.RedrawWindow(main, None, None, 0x185)
    samples = {id: sample(id) for id in ids}
    assert all(enable(id) == enabled for id in ids), (state, "unexpected control state")
    assert samples == dict(zip(ids, colors)), (state, samples)


def start_fetch():
    command(ID.FETCH)
    wait(lambda: "Fetching Atlas" in status() and not enable(ID.REFRESH), "delayed fetch")


def body():
    ssh_log = fake_ssh()
    env.update(GIT_SSH_COMMAND="'" + (tools / "ssh.exe").as_posix() + "'", GIT_SSH_VARIANT="ssh")
    git_repository(atlas, {"README.md": "# Atlas\n"}, "Create workspace")
    run("git", "clone", "-q", "--bare", str(atlas), env["REPOMAN_TEST_GIT_ROOT"])
    g("remote", "add", "origin", "ssh://example.invalid/repo", cwd=atlas)
    (atlas / "audio-preview.wav").write_bytes(b"RIFF\x00fixture")
    workspaces(("Development", [atlas]))
    start_at(atlas)
    ready(atlas.name, 1)
    settled()
    inspect("Ready", WORKING, True, [CANVAS] * 4)
    edit(ID.NEW_WORKSPACE, "New workspace", "Empty workspace")
    wait(lambda: label(ID.TITLE) == "Empty workspace" and not enable(ID.CHANGES), "empty workspace")
    inspect("New workspace", WORKING, False, [CANVAS] * 4)
    choose(ID.WORKSPACE, 0)
    ready(atlas.name, 1)
    write(atlas / "notes.txt", "Verify refresh\n")
    command(ID.REFRESH)
    ready(atlas.name, 2)
    settled()
    inspect("After Refresh", WORKING, True, [CANVAS] * 4)
    select(0)
    wait(lambda: count(ID.SPLIT_NEW) == 1 and "audio-preview.wav" in label(ID.DIFF_LABEL), "binary preview")
    Path(str(ssh_log) + ".delay").touch()
    start_fetch()
    inspect("Fetch with binary preview", WORKING, True, [CANVAS] * 4)
    assert sample(ID.SPLIT_NEW, .85, .008) == INSPECT, ("binary diff row", sample(ID.SPLIT_NEW, .85, .008))
    shot(main, "pane-background-fetch.png")
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty workspace" and "Fetching Atlas" in status(), "switch away during fetch")
    inspect("Other workspace during fetch", WORKING, False, [CANVAS] * 4)
    choose(ID.WORKSPACE, 0)
    ready(atlas.name, 2)
    inspect("Fetch completed", WORKING, True, [CANVAS] * 4)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.REVISION_FILES) == 1, "history and changed path")
    start_fetch()
    inspect("Fetch in commit inspector", (ID.HISTORY_LIST, ID.REVISION_FILES, ID.REVISION_SUMMARY), True, [CANVAS, INSPECT, INSPECT])
    ready(atlas.name, 2)
    command(ID.TAB_CHANGES)
    wait(lambda: visible(ID.DIFF_HEADER), "changes inspector")
    start_fetch()
    inspect("Fetch in changes inspector", (ID.HISTORY_LIST, ID.REVISION_FILES), True, [CANVAS] * 2)
    ready(atlas.name, 2)


test(body)
