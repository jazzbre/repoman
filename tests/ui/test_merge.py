from harness import *

MERGE_KIND, MERGE_PREVIEW = ID.FIRST_FIELD_ID + 2, ID.FIRST_FIELD_ID + 3


def head(revision="HEAD"):
    return g("rev-parse", revision)


def merge_dialog(branch_name):
    click(branch_menu(branch_name), MENU.Merge)
    box = dialog("Merge")
    wait(lambda: text(child(box, MERGE_PREVIEW)), "merge preview")
    return box


def merge(branch_name, kind, expected_preview, expected_notice, remembered=None):
    box = merge_dialog(branch_name)
    if remembered is not None:
        assert send(child(box, MERGE_KIND), 0x147, 0, 0) == remembered, "remembered merge option"
    preview = text(child(box, MERGE_PREVIEW))
    assert expected_preview in preview, preview
    send(child(box, MERGE_KIND), 0x14E, kind, 0)
    answer(box)
    wait(lambda: expected_notice in status(), expected_notice)
    settled()


def reset_main(to):
    if (git / ".git/MERGE_HEAD").exists():
        g("merge", "--abort")
    g("reset", "-q", "--hard", to)
    g("clean", "-qfd")
    command(ID.REFRESH)
    settled()


def body():
    git_repository(git, {"a.txt": "one\ntwo\nthree\n"})
    base = head()
    g("switch", "-qc", "ahead")
    git_commit(git, "ahead work", {"b.txt": "ahead\n"})
    g("switch", "-q", "main")
    git_commit(git, "main work", {"c.txt": "main work\n"})
    g("switch", "-qc", "tidy", base)
    git_commit(git, "tidy work", {"d.txt": "tidy\n"})
    g("switch", "-qc", "clash", base)
    git_commit(git, "clash work", {"a.txt": "one\nclash two\nthree\n"})
    g("switch", "-q", "main")
    main_tip = git_commit(git, "main edit", {"a.txt": "one\nmain two\nthree\n"})
    g("switch", "-qc", "forward")
    git_commit(git, "forward work", {"e.txt": "forward\n"})
    g("switch", "-q", "main")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()

    box = merge_dialog("forward")
    time.sleep(0.4)
    shot(box, "merge-dialog.png")
    answer(box, IDCANCEL)
    assert head() == main_tip

    merge("forward", 0, "Default fast-forwards", "Ready")
    assert head() == head("forward"), "fast-forwarded"
    reset_main(main_tip)

    merge("tidy", 1, "without conflicts", "Ready")
    assert len(g("rev-list", "--parents", "-n1", "HEAD").split()) == 3, "merge commit"
    reset_main(main_tip)

    merge("tidy", 2, "without conflicts", "Squashed tidy")
    assert head() == main_tip and g("diff", "--cached", "--name-only") == "d.txt"
    reset_main(main_tip)

    merge("tidy", 3, "without conflicts", "without committing", remembered=2)
    assert head() == main_tip and (git / ".git/MERGE_HEAD").exists()
    reset_main(main_tip)

    merge("ahead", 0, "without conflicts", "Ready")
    reset_main(main_tip)

    merge("clash", 0, "conflict in a.txt", "stopped on conflicts")
    assert "<<<<<<<" in (git / "a.txt").read_text()
    shot(main, "merge-conflict.png")
    reset_main(main_tip)


test(body)
