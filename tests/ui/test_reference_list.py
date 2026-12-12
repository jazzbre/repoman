import threading
from harness import *

BRANCHES = REMOTES = 3400
u.GetUpdateRect.argtypes = [w.HWND, c.POINTER(w.RECT), w.BOOL]
u.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(c.c_size_t)]


def worst_stall(action, seconds):
    latencies, unpainted, stop = [], [], []

    def probe():
        result = c.c_size_t()
        while not stop:
            started = time.perf_counter()
            u.SendMessageTimeoutW(main, 0, 0, 0, 2, 20000, c.byref(result))
            latencies.append(time.perf_counter() - started)
            if u.GetUpdateRect(control(ID.REPOSITORIES), None, False):
                unpainted.append(time.perf_counter())
            time.sleep(0.01)
    thread = threading.Thread(target=probe)
    thread.start()
    action()
    time.sleep(seconds)
    stop.append(1)
    thread.join()
    longest_unpainted, run_start, previous = 0, None, None
    for stamp in unpainted:
        if previous is None or stamp - previous > 0.05:
            run_start = stamp
        longest_unpainted = max(longest_unpainted, stamp - run_start)
        previous = stamp
    return max(latencies), longest_unpainted


def git_references_stay_responsive():
    big = git_repository(fixture / "Gamma", {"file.txt": "Gamma\n"}, "base")
    small = git_repository(fixture / "Alpha", {"file.txt": "Alpha\n"}, "base")
    commit_id = g("rev-parse", "HEAD", cwd=big)
    packed = "".join(f"{commit_id} refs/heads/feature/branch_{index:04}\n" for index in range(BRANCHES))
    packed += "".join(f"{commit_id} refs/remotes/origin/feature/remote_{index:04}\n" for index in range(REMOTES))
    (big / ".git/packed-refs").write_text("# pack-refs with: peeled fully-peeled sorted \n" + packed, encoding="utf-8", newline="\n")
    workspaces(("Big", [big]), ("Small", [small]))
    start_at(big)
    expected = 5 + 1 + 1 + 1
    wait(lambda: reference_rows() == expected, f"{expected} reference rows")

    results = []
    for index, name in [(1, "Small"), (0, "Big"), (1, "Small"), (0, "Big")]:
        stall, unpainted = worst_stall(lambda: choose(ID.WORKSPACE, index), 2.5)
        wait(lambda: label(ID.TITLE) in ("Gamma", "Alpha"), "repository shown")
        results.append((name, round(stall * 1000), round(unpainted * 1000)))
    assert all(stall < 150 and unpainted < 150 for _, stall, unpainted in results), results
    wait(lambda: reference_rows() == expected, "rows restored after switching back")

    set_text(control(ID.REF_FILTER), "branch_004")
    wait(lambda: reference_rows() == 5 + 1 + 10, "filtered rows")
    set_text(control(ID.REF_FILTER), "")
    wait(lambda: reference_rows() == expected, "unfiltered rows")

    refs = control(ID.REFS)
    send(main, 0x28, refs, 1)
    key(refs, VK.HOME)
    wait(lambda: focused_row(ID.REFS) == 0, "Home focuses the Branches group")
    key(refs, VK.LEFT)
    wait(lambda: reference_rows() == expected - 2, "Branches collapsed with Left")
    key(refs, VK.RIGHT)
    wait(lambda: reference_rows() == expected, "Branches expanded with Right")
    key(refs, VK.RETURN)
    wait(lambda: reference_rows() == expected - 2, "Branches collapsed with Enter")
    key(refs, VK.RETURN)
    wait(lambda: reference_rows() == expected, "Branches expanded with Enter")
    key(refs, VK.DOWN)
    wait(lambda: focused_row(ID.REFS) == 1, "Down focuses the feature folder")
    stall, _ = worst_stall(lambda: key(refs, VK.RIGHT), 2.5)
    wait(lambda: reference_rows() == expected + BRANCHES, "feature folder expanded")
    assert stall < 0.15, f"expanding {BRANCHES} branches stalled the UI for {stall * 1000:.0f} ms"
    key(refs, VK.DOWN)
    wait(lambda: focused_row(ID.REFS) == 2, "Down selects the first branch")
    wait(lambda: visible(ID.HISTORY_LIST), "history opened for the selected branch")
    send(refs, 0x1013, 7, 0)
    time.sleep(0.5)
    shot(main, "references-list.png", [ID.REFS])
    close()


def svn_references():
    working_copy = svn_repository(fixture / "Working")
    workspaces(("S", [working_copy]))
    start_at(working_copy)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: reference_rows() == 2, "Working copy group plus project URL")


def body():
    git_references_stay_responsive()
    svn_references()


test(body)
