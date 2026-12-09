from harness import *


def selected_rows():
    rows, last = [], -1
    while True:
        last = send(control(ID.HISTORY_LIST), 0x100C, last, 0x2)
        if last < 0:
            return rows
        rows.append(last)


def history_menu(mouse=False):
    settled()
    return menu_at(ID.HISTORY_LIST, mouse)


def commit(name):
    return git_commit(git, name, {f"{name}.txt": name + "\n"})


def body():
    git_repository(git)
    base = commit("c0")
    ids = {name: commit(name) for name in ["c1", "c2", "c3"]}
    workspaces(("Tests", [git]))
    start_at(git)
    settled()
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) == 4, "four commits")
    select(0, ID.HISTORY_LIST)
    set_item_state(ID.HISTORY_LIST, -1, 0, 0x3)
    set_item_state(ID.HISTORY_LIST, 2, 0x2, 0x2)
    set_item_state(ID.HISTORY_LIST, 0, 0x3, 0x3)
    wait(lambda: selected_rows() == [0, 2], "c3 and c1 selected")
    wait(lambda: "c3" in label(ID.REVISION_SUMMARY), "details show the focused commit")
    set_item_state(ID.HISTORY_LIST, 2, 0x3, 0x3)
    wait(lambda: "c1" in label(ID.REVISION_SUMMARY) and selected_rows() == [0, 2], "details follow focus inside the selection")
    set_item_state(ID.HISTORY_LIST, 0, 0x3, 0x3)
    wait(lambda: "c3" in label(ID.REVISION_SUMMARY), "details back on c3")
    shot(main, "history-multiselect.png", [ID.HISTORY_LIST, ID.REVISION_SUMMARY])

    menu = history_menu()
    names = list(labels(menu).values())
    assert "Save 2 Commits as One Patch…" in names and "Copy 2 SHAs\tCtrl+C" in names, names
    click(menu, MENU.CopyPatch)
    wait(lambda: (clipboard() or "").count("From ") >= 2, "patch on clipboard")
    patch = clipboard()
    assert patch.index("Subject: [PATCH] c1") < patch.index("Subject: [PATCH] c3"), "oldest first"
    replay = fixture / "replay"
    run("git", "clone", "-q", str(git), str(replay))
    run("git", "-C", str(replay), "reset", "-q", "--hard", base)
    (fixture / "two.patch").write_text(patch.replace("\r\n", "\n"), encoding="utf-8", newline="\n")
    run("git", "-C", str(replay), "-c", "user.name=T", "-c", "user.email=t@example.invalid", "am", "-q", str(fixture / "two.patch"))
    assert run("git", "-C", str(replay), "log", "--format=%s", "-2").split() == ["c3", "c1"] and not (replay / "c2.txt").exists()

    click(history_menu(), MENU.CopyRevision)
    wait(lambda: clipboard() == ids["c3"] + "\r\n" + ids["c1"], "SHAs on clipboard")

    commit("c4")
    command(ID.REFRESH)
    wait(lambda: count(ID.HISTORY_LIST) == 5, "new commit loaded")
    wait(lambda: selected_rows() == [1, 3], f"selection follows commits after refresh ({selected_rows()})")

    names = list(labels(history_menu(mouse=True)).values())
    dismiss_menu()
    assert selected_rows() == [0] and "Copy SHA\tCtrl+C" in names, (selected_rows(), names)


test(body)
