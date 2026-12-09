from harness import *

alpha = fixture / "Alpha"
beta = fixture / "Beta"
u.InvalidateRect.argtypes = [w.HWND, c.c_void_p, w.BOOL]
u.GetUpdateRect.argtypes = [w.HWND, c.c_void_p, w.BOOL]
u.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(c.c_size_t)]
PAINTED = ["WORKSPACE", "REPOSITORIES", "ADD_REPO", "TITLE", "CHANGES_LABEL", "CHANGES", "STATUS", "LOCAL_PAGE", "REFS", "SPLIT_OLD", "SPLIT_NEW"]


def hold_status(name):
    (fixture / ("entered-" + name)).unlink(missing_ok=True)
    (fixture / ("hold-" + name)).touch()


def status_entered(name):
    wait(lambda: (fixture / ("entered-" + name)).exists(), "status gate " + name)


def release_status(name):
    (fixture / ("hold-" + name)).unlink(missing_ok=True)


def click_tab(index):
    strip = control(ID.REPOSITORIES)
    area = w.RECT()
    assert send(strip, 0x198, index, c.addressof(area)) != -1
    point = ((area.left + area.right) // 2) | (((area.top + area.bottom) // 2) << 16)
    assert post(strip, 0x201, 1, point) and post(strip, 0x202, 0, point)


def can_paint():
    for name in PAINTED:
        hwnd = control(getattr(ID, name))
        assert u.IsWindowVisible(hwnd), ("hidden", name)
        assert u.InvalidateRect(hwnd, None, False)
        result = c.c_size_t()
        assert u.SendMessageTimeoutW(hwnd, 15, 0, 0, 2, 500, c.byref(result)), ("unresponsive", name)
        assert not u.GetUpdateRect(hwnd, None, False), ("unpainted", name)


def body():
    real_git = shutil.which("git", path=os.environ["PATH"])
    for repository in (alpha, beta):
        git_repository(repository, {repository.name + ".txt": "Original\n"}, "Initial " + repository.name)
        write(repository / (repository.name + ".txt"), "Changed " + repository.name + "\n")
    write(beta / "extra.txt", "Extra\n")
    workspaces(("Tests", [alpha, beta]))
    build_tool("status_gate.rs", "git")
    env.update(TAB_TEST_DIR=str(fixture), TAB_TEST_GIT=real_git)
    start_at(alpha)
    ready("Alpha", 1)
    strip, combo = control(ID.REPOSITORIES), control(ID.WORKSPACE)
    send(strip, 0x19A, 0, 7123)
    send(combo, 0x151, 0, 8123)
    assert send(strip, 0x199, 0, 0) == 7123 and send(combo, 0x150, 0, 0) == 8123

    hold_status("Beta")
    click_tab(1)
    status_entered("Beta")
    wait(lambda: "Refreshing Beta" in status(), "cold status")
    assert label(ID.TITLE) == "Beta" and count() == 0 and not enable(ID.PREPARE) and not enable(ID.COMMIT)
    assert send(strip, 0x199, 0, 0) == 7123 and send(combo, 0x150, 0, 0) == 8123, "the tab strip and selector were not rebuilt"
    assert label(ID.LOCAL_PAGE) == "Local Changes"
    can_paint()
    hold_status("Alpha")
    click_tab(0)
    status_entered("Alpha")
    assert count() == 1 and "Alpha.txt" in label(ID.DIFF_LABEL) and not enable(ID.PREPARE)
    can_paint()
    release_status("Beta")
    wait(lambda: "Refreshing Beta" not in status(), "completion in the inactive tab")
    assert label(ID.TITLE) == "Alpha" and count() == 1
    release_status("Alpha")
    ready("Alpha", 1)

    command(ID.SORT_STATUS)
    wait(lambda: enable(ID.REFRESH) and "Ready" in status(), "sort changed")
    hold_status("Beta")
    click_tab(1)
    status_entered("Beta")
    assert count() == 2 and label(ID.CHANGES_LABEL) == "Unstaged (2)" and "Beta.txt" in label(ID.DIFF_LABEL), "cached rows shown before the refresh finishes"
    (fixture / "fail-Beta").touch()
    release_status("Beta")
    wait(lambda: "Test refresh failure" in status() and enable(ID.REFRESH), "status failure")
    assert count() == 2 and "Beta.txt" in label(ID.DIFF_LABEL)
    (fixture / "fail-Beta").unlink()
    command(ID.REFRESH)
    ready("Beta", 2)
    can_paint()

    click_tab(0)
    ready("Alpha", 1)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: "Initial Alpha" in label(ID.REVISION_SUMMARY), "Alpha history")
    click_tab(1)
    ready("Beta", 2)
    hold_status("Alpha")
    click_tab(0)
    status_entered("Alpha")
    assert visible(ID.HISTORY_LIST) and count(ID.HISTORY_LIST) == 1 and "Initial Alpha" in label(ID.REVISION_SUMMARY)
    assert not visible(ID.CHANGES) and not visible(ID.UNSTAGE)
    release_status("Alpha")
    ready("Alpha", 1)


test(body)
