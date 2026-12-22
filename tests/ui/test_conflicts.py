from harness import *

REMOTE, BRANCH, INTO, REBASE, AUTOSTASH = range(ID.FIRST_FIELD_ID, ID.FIRST_FIELD_ID + 5)
origin = fixture / "origin.git"
local = fixture / "local"
other = fixture / "other"


def pull(rebase):
    wait(lambda: enable(ID.PULL) and count(ID.HISTORY_LIST) >= 1, "pull enabled and history loaded")
    time.sleep(0.5)
    box = open_dialog(ID.PULL, "Pull")
    remotes, _ = combo_items(box, REMOTE)
    branches, branch = combo_items(box, BRANCH)
    assert remotes == ["origin"], remotes
    assert branches[branch] == "origin/master", branches
    assert text(child(box, INTO)) == "master", text(child(box, INTO))
    set_checked(box, REBASE, rebase)
    set_checked(box, AUTOSTASH, False)
    answer(box)


def select_first():
    settled()
    time.sleep(0.5)
    select(0)


def banner():
    return label(ID.SEQUENCE_LABEL) if visible(ID.SEQUENCE_LABEL) else None


def diverge(content_local, content_remote):
    git_commit(other, "remote change", {"conflict.txt": content_remote})
    g("push", "-q", "origin", "master", cwd=other)
    git_commit(local, "local change", {"conflict.txt": content_local})
    command(ID.REFRESH)


def conflict_text():
    return (local / "conflict.txt").read_bytes().replace(b"\r", b"")


def line_pixel(needle):
    bounds = w.RECT()
    u.GetClientRect(control(ID.DIFF), c.byref(bounds))
    image = capture(control(ID.DIFF))
    point = line_point(line_of(needle))
    origin = w.POINT(0, 0)
    u.ClientToScreen(control(ID.DIFF), c.byref(origin))
    return pixel(image, bounds.right - 40, point.y - origin.y)


def merge_conflict_resolved_with_theirs():
    diverge("one\nlocal two\nthree\nfour\nfive\nsix\nlocal seven\n", "one\nremote two\nthree\nfour\nfive\nsix\nremote seven\n")
    pull(rebase=False)
    wait(lambda: (banner() or "").startswith("1 conflict"), "merge banner")
    assert not enable(ID.CONTINUE_SEQUENCE) and not visible(ID.SKIP_SEQUENCE)
    select_first()
    wait(lambda: "<<<<<<< HEAD" in diff_text() and visible(ID.DIFF), "conflict view")
    wait(lambda: not visible(ID.SPLIT_NEW), "unified diff forced")
    wait(lambda: label(ID.CONFLICT_POSITION) == "Conflict 1 of 2" and visible(ID.CONFLICT_NEXT), "conflict navigation")
    wait(lambda: visible(MENU.TakeOurs) and visible(MENU.TakeTheirs), "take buttons on the current conflict")
    settled()
    assert line_pixel("local two") != line_pixel("three"), "ours band fills the line"
    assert line_pixel("remote two") != line_pixel("three"), "theirs band fills the line"
    shot(main, "conflict-merge.png", [ID.SEQUENCE_LABEL, ID.CHANGES, ID.DIFF])
    key(control(ID.DIFF), 0x76)
    wait(lambda: label(ID.CONFLICT_POSITION) == "Conflict 2 of 2", "F7 moves to the next conflict")
    press(ID.CONFLICT_PREVIOUS)
    wait(lambda: label(ID.CONFLICT_POSITION) == "Conflict 1 of 2", "previous conflict")
    click(diff_menu_at_line(line_of("local two")), MENU.TakeTheirs)
    wait(lambda: b"remote two" in conflict_text() and conflict_text().count(b"<<<<<<<") == 1, "took theirs in the first conflict")
    wait(lambda: label(ID.CONFLICT_POSITION) == "Conflict 1 of 1", "diff refreshed")
    press(MENU.TakeTheirs)
    wait(lambda: conflict_text() == b"one\nremote two\nthree\nfour\nfive\nsix\nremote seven\n", "took theirs with the button")
    wait(lambda: "<<<<<<<" not in diff_text() and not visible(ID.CONFLICT_NEXT), "diff refreshed")
    select_first()
    click(menu_at(ID.CHANGES), MENU.MarkResolved)
    wait(lambda: (banner() or "").startswith("Ready to continue") and enable(ID.CONTINUE_SEQUENCE), "ready to continue")
    shot(main, "conflict-ready.png", [ID.SEQUENCE_LABEL, ID.CHANGES, ID.DIFF])
    press(ID.CONTINUE_SEQUENCE)
    wait(lambda: banner() is None, "merge finished")
    assert g("log", "-1", "--format=%P", cwd=local).count(" ") == 1, "merge commit"


def rebase_conflict_resolved_with_mine():
    g("push", "-q", "origin", "master", cwd=local)
    g("pull", "-q", "--no-edit", "--no-rebase", "origin", "master", cwd=other)
    diverge("one\nmine again\nthree\n", "one\ntheirs again\nthree\n")
    pull(rebase=True)
    wait(lambda: "Rebasing master" in (banner() or "") and visible(ID.SKIP_SEQUENCE), "rebase banner")
    shot(main, "conflict-rebase.png", [ID.SEQUENCE_LABEL, ID.CHANGES, ID.DIFF])
    select_first()
    wait(lambda: "<<<<<<<" in diff_text(), "rebase conflict view")
    click(menu_at(ID.CHANGES), MENU.UseMine)
    confirm("Resolve using mine", IDOK)
    wait(lambda: enable(ID.CONTINUE_SEQUENCE), "mine resolved")
    assert conflict_text() == b"one\nmine again\nthree\n", "use mine during a rebase keeps the local commit's version"
    press(ID.CONTINUE_SEQUENCE)
    wait(lambda: banner() is None, "rebase finished")
    assert g("log", "-1", "--format=%s", cwd=local) == "local change"


def abort_restores_the_branch():
    g("push", "-q", "-f", "origin", "master", cwd=local)
    g("fetch", "-q", "origin", cwd=other)
    g("reset", "-q", "--hard", "origin/master", cwd=other)
    write(other / "merged.txt", "merged cleanly\n")
    diverge("one\nabort mine\nthree\n", "one\nabort theirs\nthree\n")
    before = g("rev-parse", "HEAD", cwd=local)
    pull(rebase=False)
    wait(lambda: (banner() or "").startswith("1 conflict"), "second merge banner")
    select_first()
    wait(lambda: label(ID.CONFLICT_POSITION) == "Conflict 1 of 1" and visible(MENU.TakeOurs), "conflict shown before aborting")
    write(local / "merged.txt", "edited after the merge started\n")
    press(ID.ABORT_SEQUENCE)
    confirm("repoman", IDYES)
    box = dialog("repoman")
    assert "merged.txt" in "\n".join(title(item) for item in descendants(box)), "blocked file listed"
    answer(box, IDYES)
    wait(lambda: banner() is None, "aborted after discarding")
    assert not (local / "merged.txt").exists()
    assert g("rev-parse", "HEAD", cwd=local) == before and g("status", "--porcelain", cwd=local) == ""


def body():
    run("git", "init", "-q", "--bare", "-b", "master", str(origin))
    seed = git_repository(fixture / "seed", {"conflict.txt": "one\ntwo\nthree\n"}, "base", branch="master")
    g("push", "-q", str(origin), "HEAD:master", cwd=seed)
    for clone in (local, other):
        run("git", "clone", "-q", str(origin), str(clone))
        g("config", "user.name", "T", cwd=clone)
        g("config", "user.email", "t@t", cwd=clone)
    library.write_text(json.dumps({"workspaces": [{"name": "W", "repositories": [{"kind": "Git", "root": str(local)}]}]}), encoding="utf8")
    session.write_text(json.dumps({"active_workspace": "W", "active_repositories": {"W": str(local)}}), encoding="utf8")
    start_at(local)
    unified_diff()
    merge_conflict_resolved_with_theirs()
    rebase_conflict_resolved_with_mine()
    abort_restores_the_branch()


test(body)
