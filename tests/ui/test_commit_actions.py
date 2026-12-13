from harness import *

FIRST, SECOND, THIRD, FOURTH = (ID.FIRST_FIELD_ID + index for index in range(4))
svn_store = fixture / "svn store"
svn_trunk = fixture / "svn trunk"


def head_subject():
    return g("log", "-1", "--format=%s")


def banner():
    return label(ID.SEQUENCE_LABEL) if visible(ID.SEQUENCE_LABEL) else ""


def refreshed():
    command(ID.REFRESH)
    settled()


def show_history():
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) > 0, "history rows")
    settled()


def shows_subject(subject):
    paragraphs = label(ID.REVISION_SUMMARY).replace("\r", "").split("\n\n")
    return len(paragraphs) > 2 and paragraphs[2].split("\n")[0] == subject


def select_revisions(*subjects):
    show_history()
    rows = []
    for subject in subjects:
        for row in range(count(ID.HISTORY_LIST)):
            set_item_state(ID.HISTORY_LIST, -1, 0, 0x3)
            set_item_state(ID.HISTORY_LIST, row, 0x3, 0x3)
            try:
                wait(lambda: shows_subject(subject), "summary for " + subject, 1)
            except AssertionError:
                continue
            rows.append(row)
            break
        else:
            raise AssertionError(f"no history row for {subject}")
    set_item_state(ID.HISTORY_LIST, -1, 0, 0x3)
    for row in rows:
        set_item_state(ID.HISTORY_LIST, row, 0x2, 0x2)
    set_item_state(ID.HISTORY_LIST, rows[0], 0x3, 0x3)
    time.sleep(0.3)
    settled()


def revision_menu(*subjects):
    select_revisions(*subjects)
    return menu_at(ID.HISTORY_LIST)


def expect_preview(box, field, expected):
    wait(lambda: text(child(box, field)), "revision preview")
    assert expected in text(child(box, field)), text(child(box, field))


def run_form(subjects, command_id, caption, fill=None, preview=None):
    click(revision_menu(*subjects), command_id)
    box = dialog(caption)
    if preview:
        expect_preview(box, *preview)
    if fill:
        fill(box)
    answer(box)
    return box


def git_menu_labels():
    menu = revision_menu("main-two")
    names = list(labels(menu).values())
    time.sleep(0.3)
    shot(menu[0], "commit-actions-menu.png")
    dismiss_menu()
    for expected in ["Checkout Commit…", "Reset 'main' to Here…", "Cherry-pick Commit…", "Revert Commit…"]:
        assert expected in names, names
    names = list(labels(revision_menu("main-two", "main-one")).values())
    dismiss_menu()
    assert "Cherry-pick 2 Commits…" in names and "Revert 2 Commits…" in names and "Checkout Commit…" not in names, names


def revert_and_cherry_pick():
    run_form(["main-two"], MENU.RevertRevision, "Revert", preview=(THIRD, "Revert can be done without conflicts."))
    wait(lambda: head_subject() == 'Revert "main-two"' and not (git / "two.txt").exists(), "reverted main-two")
    run_form(["feature-pick"], MENU.CherryPick, "Cherry-pick", lambda box: set_checked(box, THIRD, True), (FOURTH, "Cherry-pick can be done without conflicts."))
    wait(lambda: head_subject() == "feature-pick" and (git / "pick.txt").exists(), "cherry-picked feature-pick")
    assert "(cherry picked from commit " in g("log", "-1", "--format=%b"), "-x records the original commit"


def cherry_pick_conflict_continues():
    run_form(["feature-clash"], MENU.CherryPick, "Cherry-pick", lambda box: shot(box, "commit-actions-cherry-pick-preview.png"), preview=(FOURTH, "Cherry-pick will have a conflict in shared.txt."))
    wait(lambda: "stopped on conflicts" in status(), "cherry-pick stopped on the conflict")
    command(ID.LOCAL_PAGE)
    wait(lambda: "Cherry-picking" in banner(), "conflict banner")
    shot(main, "commit-actions-conflict.png", [ID.SEQUENCE_LABEL, ID.CHANGES])
    write(git / "shared.txt", "resolved\n")
    g("add", "shared.txt")
    refreshed()
    wait(lambda: enable(ID.CONTINUE_SEQUENCE), "ready to continue")
    press(ID.CONTINUE_SEQUENCE)
    wait(lambda: banner() == "" and head_subject() == "feature-clash", "cherry-pick continued")
    assert (git / "shared.txt").read_text() == "resolved\n"


def revert_two_without_committing():
    before = g("rev-parse", "HEAD")
    run_form(["feature-pick", "main-one"], MENU.RevertRevision, "Revert", lambda box: set_checked(box, SECOND, True), (THIRD, "Revert can be done without conflicts."))
    wait(lambda: "without committing" in status(), "reverted without committing")
    assert g("rev-parse", "HEAD") == before
    assert not (git / "pick.txt").exists() and not (git / "one.txt").exists()


def reset_modes(ids):
    write(git / "two.txt", "untracked content\n")
    click(revision_menu("main-two"), MENU.ResetToHere)
    box = dialog("Reset")
    expect_preview(box, FOURTH, "two.txt")
    answer(box, IDCANCEL)
    assert (git / "two.txt").read_text() == "untracked content\n"
    (git / "two.txt").unlink()

    write(git / "a.txt", "staged edit\n")
    g("add", "a.txt")
    write(git / "a.txt", "a\n")
    write(git / "shared.txt", "unstaged edit\n")
    write(git / "unrelated.txt", "keep me\n")
    for number in range(6):
        write(git / f"staged {number}.txt", "new\n")
    g("add", *[f"staged {number}.txt" for number in range(6)])
    click(revision_menu("main-one"), MENU.ResetToHere)
    box = dialog("Reset")
    modes, selected = combo_items(box, THIRD)
    assert modes[selected].startswith("Mixed"), modes
    assert text(child(box, FIRST)) == "main"
    preview = text(child(box, FOURTH)).splitlines()
    assert preview[1:] == sorted(["a.txt", "one.txt", "pick.txt", "shared.txt"] +
                                 [f"staged {number}.txt" for number in range(6)]), preview
    shot(box, "commit-actions-reset.png")
    choose_combo(box, THIRD, 2)
    answer(box, IDCANCEL)
    assert g("show", ":a.txt") == "staged edit"
    assert (git / "shared.txt").read_text() == "unstaged edit\n"
    click(revision_menu("main-one"), MENU.ResetToHere)
    box = dialog("Reset")
    choose_combo(box, THIRD, 2)
    answer(box)
    wait(lambda: g("rev-parse", "HEAD") == ids["main-one"] and g("status", "--porcelain") == "?? unrelated.txt", "hard reset to main-one")
    (git / "unrelated.txt").unlink()
    refreshed()
    run_form(["base-setup"], MENU.ResetToHere, "Reset", lambda box: choose_combo(box, THIRD, 0),
             (FOURTH, "No staged or unstaged changes found"))
    wait(lambda: g("rev-parse", "HEAD") == ids["base-setup"], "soft reset to base-setup")
    assert "one.txt" in g("diff", "--cached", "--name-only"), "soft reset keeps the changes staged"
    g("reset", "-q", "--hard", ids["main-one"])
    refreshed()


def checkout_with_stash(ids):
    write(git / "a.txt", "local edit\n")
    refreshed()
    run_form(["base-setup"], MENU.CheckoutRevision, "Checkout commit", lambda box: set_checked(box, THIRD, True))
    wait(lambda: g("rev-parse", "HEAD") == ids["base-setup"], "detached at base-setup")
    settled()
    assert run("git", "symbolic-ref", "-q", "HEAD", cwd=git, check=False) == "", "HEAD is detached"
    assert (git / "a.txt").read_text() == "local edit\n", "local changes reapplied"
    g("checkout", "-q", "--", "a.txt")
    g("switch", "-q", "main")
    refreshed()


def revert_merge_asks_for_parent():
    g("switch", "-q", "-c", "side")
    git_commit(git, "side-work", {"side.txt": "side\n"})
    g("switch", "-q", "main")
    g("-c", "user.name=Test", "-c", "user.email=test@example.invalid", "merge", "-q", "--no-ff", "-m", "merge-side", "side")
    refreshed()
    click(revision_menu("merge-side"), MENU.RevertRevision)
    box = dialog("Revert")
    parents, selected = combo_items(box, THIRD)
    assert len(parents) == 2 and parents[selected].startswith("1"), parents
    expect_preview(box, FOURTH, "without conflicts")
    answer(box)
    wait(lambda: head_subject() == 'Revert "merge-side"' and not (git / "side.txt").exists(), "merge reverted to parent 1")


def git_actions():
    ids = {"base-setup": git_commit(git, "base-setup", {"shared.txt": "base\n", "a.txt": "a\n"})}
    g("branch", "feature")
    for name in ["main-one", "main-two"]:
        ids[name] = git_commit(git, name, {name.split("-")[1] + ".txt": name + "\n"})
    git_commit(git, "main-clash", {"shared.txt": "main\n"})
    g("switch", "-q", "feature")
    git_commit(git, "feature-pick", {"pick.txt": "pick\n"})
    git_commit(git, "feature-clash", {"shared.txt": "feature\n"})
    g("switch", "-q", "main")
    start_at(git)
    settled()
    git_menu_labels()
    revert_and_cherry_pick()
    cherry_pick_conflict_continues()
    revert_two_without_committing()
    reset_modes(ids)
    checkout_with_stash(ids)
    revert_merge_asks_for_parent()
    close()


def svn_content():
    return (svn_trunk / "file.txt").read_text()


def svn_revision():
    return run("svn", "info", "--show-item", "revision", cwd=svn_trunk)


def svn_reset_working_copy():
    run("svn", "revert", "-q", "-R", ".", cwd=svn_trunk)
    run("svn", "update", "-q", cwd=svn_trunk)
    choose(ID.REPOSITORIES, 1)
    refreshed()


def svn_actions():
    run("svnadmin", "create", str(svn_store))
    url = svn_store.as_uri()
    run("svn", "mkdir", "-q", "-m", "layout", url + "/trunk", url + "/branches")
    run("svn", "checkout", "-q", url + "/trunk", str(svn_trunk))
    lines = ""
    revisions = {}
    for name in ["svn-one", "svn-two", "svn-three"]:
        lines += name + "\n"
        write(svn_trunk / "file.txt", lines)
        run("svn", "add", "-q", "--force", ".", cwd=svn_trunk)
        run("svn", "commit", "-q", "-m", name, cwd=svn_trunk)
        revisions[name] = run("svn", "info", "--show-item", "last-changed-revision", "file.txt", cwd=svn_trunk)
    run("svn", "update", "-q", cwd=svn_trunk)
    workspaces(("Commits", [git, svn_trunk]))
    start_at(git)
    choose(ID.REPOSITORIES, 1)
    ready(svn_trunk.name)
    names = list(labels(revision_menu("svn-two")).values())
    dismiss_menu()
    for expected in ["Create Branch/Tag from Revision…", "Update Working Copy to Revision…", "Revert to This Revision…", "Revert Changes from This Revision…"]:
        assert expected in names, names
    assert "Cherry-pick Commit…" not in names, names

    click(revision_menu("svn-three"), MENU.RevertRevision)
    confirm(answer=IDYES)
    wait(lambda: svn_content() == "svn-one\nsvn-two\n", "changes from svn-three reverted")
    svn_reset_working_copy()

    click(revision_menu("svn-one"), MENU.ResetToHere)
    confirm(answer=IDYES)
    wait(lambda: svn_content() == "svn-one\n", "working copy reverted to svn-one")
    svn_reset_working_copy()

    click(revision_menu("svn-two"), MENU.CheckoutRevision)
    confirm(answer=IDYES)
    wait(lambda: svn_revision() == revisions["svn-two"] and svn_content() == "svn-one\nsvn-two\n", "updated to svn-two")
    svn_reset_working_copy()

    run_form(["svn-two"], MENU.BranchFromRevision, "Create branch or tag", lambda box: set_text(child(box, SECOND), "^/branches/from-two"))
    wait(lambda: "from-two/" in run("svn", "list", url + "/branches"), "branch created from svn-two")
    assert run("svn", "cat", url + "/branches/from-two/file.txt").split() == ["svn-one", "svn-two"]
    close()


def body():
    git_repository(git)
    workspaces(("Commits", [git]))
    git_actions()
    svn_actions()


test(body)
