from harness import *

alpha = fixture / "Alpha"
u.RedrawWindow.argtypes = [w.HWND, c.c_void_p, c.c_void_p, w.UINT]


def pane_color(id):
    hwnd = control(id)
    area = w.RECT()
    u.RedrawWindow(hwnd, None, None, 0x185)
    u.GetClientRect(hwnd, c.byref(area))
    dc = u.GetDC(hwnd)
    try:
        return gdi.GetPixel(dc, area.right - 22, area.bottom - 17)
    finally:
        u.ReleaseDC(hwnd, dc)


def fetch_keeps_history_browsable():
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) == 53 and count(ID.REVISION_FILES) == 1, "history and commit details")
    history_color = pane_color(ID.REVISION_SUMMARY)
    assert history_color not in (0xFFFFFF, 0xF0F0F0, 0xFFFFFFFF), hex(history_color)
    hold("write-Alpha")
    command(ID.FETCH)
    entered("write-Alpha")
    reported("Fetching Alpha")
    assert enable(ID.HISTORY_LIST) and enable(ID.REVISION_SUMMARY) and enable(ID.REVISION_FILES) and not enable(ID.FETCH) and not enable(ID.COMMIT)
    assert pane_color(ID.REVISION_SUMMARY) == history_color and count(ID.HISTORY_LIST) == 53 and "Revision number" in label(ID.REVISION_SUMMARY)
    for scheme, color in [(ID.LIGHT_SCHEME, (250, 248, 244)), (ID.REPO_SCHEME, (24, 53, 83)), (ID.DARK_SCHEME, (32, 38, 52))]:
        command(scheme)
        wait(lambda: pane_color(ID.REVISION_SUMMARY) == int.from_bytes(bytes(color), "little"), "the commit pane follows the theme during a fetch")
    select(3, ID.HISTORY_LIST)
    wait(lambda: "Revision number 048" in label(ID.REVISION_SUMMARY), "browse during a fetch")
    command(ID.TAB_CHANGES)
    wait(lambda: count(ID.SPLIT_NEW) > 0 and "history.txt" in label(ID.DIFF_HEADER), "browse a revision diff during a fetch")
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty" and "Fetching Alpha" in status(), "status from another workspace")
    choose(ID.WORKSPACE, 0)
    wait(lambda: label(ID.TITLE) == "Alpha" and enable(ID.HISTORY_LIST), "return during the fetch")
    hold("log-Alpha")
    hold("scan-Alpha")
    release("write-Alpha")
    entered("log-Alpha")
    entered("scan-Alpha")
    assert count(ID.HISTORY_LIST) == 53 and count(ID.REVISION_FILES) == 1 and "Revision number 048" in label(ID.REVISION_TITLE)
    select(5, ID.HISTORY_LIST)
    wait(lambda: "Revision number 046" in label(ID.REVISION_TITLE) and count(ID.REVISION_FILES) == 1 and count(ID.SPLIT_NEW) > 1, "details load during a slow history read")
    send(control(ID.HISTORY_LIST), 0x1014, 0, 280)
    old_top = top_row(ID.HISTORY_LIST)
    assert old_top > 1, old_top
    revision = label(ID.REVISION_TITLE)
    release("log-Alpha")
    release("scan-Alpha")
    wait(lambda: count(ID.HISTORY_LIST) == 54 and "Ready" in status(), "new history received")
    assert label(ID.REVISION_TITLE) == revision and count(ID.REVISION_FILES) == 1 and top_row(ID.HISTORY_LIST) == old_top + 1, (old_top, top_row(ID.HISTORY_LIST), label(ID.REVISION_TITLE))


def refresh_keeps_loaded_content():
    command(ID.LOCAL_PAGE)
    wait(lambda: visible(ID.CHANGES), "working copy")
    select(0)
    command(ID.DIFF_MODE)
    wait(lambda: "+Alpha a.txt" in label(ID.DIFF), "unified working diff")
    reported("Ready")
    text_before = label(ID.DIFF)
    hold("scan-Alpha")
    hold("diff-Alpha")
    command(ID.REFRESH)
    entered("scan-Alpha")
    assert label(ID.DIFF) == text_before and count() == 2
    write(alpha / "a.txt", "latest working text\n")
    release("scan-Alpha")
    entered("diff-Alpha")
    assert label(ID.DIFF) == text_before and count() == 2
    release("diff-Alpha")
    wait(lambda: "+latest working text" in label(ID.DIFF), "updated diff")
    hold("fail-status")
    command(ID.REFRESH)
    reported("Injected status failure")
    assert count() == 2 and "+latest working text" in label(ID.DIFF) and not enable(ID.PREPARE)
    release("fail-status")
    hold("fail-diff")
    command(ID.REFRESH)
    reported("Injected diff failure")
    assert "+latest working text" in label(ID.DIFF)
    release("fail-diff")
    command(ID.REFRESH)
    wait(lambda: "Ready" in status() and "failure" not in status(), "diff retry")
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) == 54 and count(ID.REVISION_FILES) > 0, "return to history")
    hold("fail-log")
    command(ID.REFRESH)
    reported("Injected log failure")
    assert count(ID.HISTORY_LIST) == 54 and count(ID.REVISION_FILES) > 0
    select(3, ID.HISTORY_LIST)
    wait(lambda: count(ID.REVISION_FILES) == 1 and "Revision number 049" in label(ID.REVISION_TITLE), "browse after a refresh failure")
    release("fail-log")
    command(ID.REFRESH)
    wait(lambda: "Ready" in status() and "failure" not in status(), "history retry")


def body():
    executable = gated_build()
    beta = fixture / "Beta"
    for repository in (alpha, beta):
        git_repository(repository, {"a.txt": "Original a.txt\n", "b.txt": "Original b.txt\n"}, "Initial")
    for number in range(52):
        git_commit(alpha, f"Revision number {number:03d}", {"history.txt": f"version {number}\n"})
    for repository in (alpha, beta):
        for path in ["a.txt", "b.txt"]:
            write(repository / path, f"{repository.name} {path}\n")
    remote, peer = fixture / "bare", fixture / "peer"
    run("git", "clone", "-q", "--bare", str(alpha), str(remote))
    g("remote", "add", "origin", str(remote), cwd=alpha)
    g("fetch", "-q", "origin", cwd=alpha)
    run("git", "clone", "-q", str(remote), str(peer))
    git_commit(peer, "New fetched commit", {"history.txt": "remote update\n"})
    g("push", "-q", cwd=peer)
    library.write_text(json.dumps({"workspaces": [{"name": "Development", "repositories": [{"root": str(repository), "kind": "Git"} for repository in [alpha, beta]]},
                                                  {"name": "Empty"}]}), encoding="utf-8")
    session.write_text(json.dumps({"active_workspace": "Development", "active_repositories": {"Development": str(alpha)}}), encoding="utf-8")
    start_at(alpha, executable)
    ready("Alpha", 2)
    reported("Ready")
    fetch_keeps_history_browsable()
    refresh_keeps_loaded_content()


test(body)
