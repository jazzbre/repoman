from harness import *


def unstaged(expected):
    wait(lambda: label(ID.CHANGES_LABEL) == f"Unstaged ({expected})", f"Unstaged ({expected}), now {label(ID.CHANGES_LABEL)!r}")


def returning_refreshes_with_a_throttle(first, second):
    unstaged(0)
    command(ID.REFRESH)
    settled()
    write(first / "b.txt", "new\n")
    send(main, 0x1C, 1, 0)
    time.sleep(0.5)
    assert label(ID.CHANGES_LABEL) == "Unstaged (0)", "refreshed again within two seconds of the last scan"
    time.sleep(2)
    send(main, 0x1C, 1, 0)
    unstaged(1)

    write(second / "c.txt", "new\n")
    write(second / "d.txt", "new\n")
    choose(ID.REPOSITORIES, 1)
    ready("Second")
    unstaged(2)

    write(second / "e.txt", "new\n")
    choose(ID.WORKSPACE, 1)
    ready("Second")
    unstaged(3)


def own_dialog_does_not_count_as_returning(first):
    choose(ID.WORKSPACE, 0)
    ready("Second")
    choose(ID.REPOSITORIES, 0)
    ready("First")
    write(first / "a.txt", "changed\n")
    command(ID.REFRESH)
    unstaged(2)
    settled()
    selection_with("a.txt")
    time.sleep(2.5)
    click(menu_at(ID.CHANGES), MENU.Restore)
    box = dialog("Discard unstaged changes")
    dialog_thread = u.GetWindowThreadProcessId(box, None)
    post(box, 0x111, IDOK, 0)
    post(main, 0x1C, 1, dialog_thread)
    wait(lambda: not u.IsWindow(box), "dialog closed")
    wait(lambda: (first / "a.txt").read_text() == "one\n", "file discarded although the app was activated from its own dialog")
    settled()
    time.sleep(2.5)
    write(first / "f.txt", "new\n")
    post(main, 0x1C, 1, k.GetCurrentThreadId())
    wait(lambda: "f.txt" in paths(), "returning from another app refreshes the list")


def body():
    first = git_repository(fixture / "First", {"a.txt": "one\n"})
    second = git_repository(fixture / "Second", {"a.txt": "one\n"})
    library.write_text(json.dumps({"workspaces": [
        {"name": "W", "repositories": [{"kind": "Git", "root": str(first)}, {"kind": "Git", "root": str(second)}]},
        {"name": "Other", "repositories": [{"kind": "Git", "root": str(second)}]}]}), encoding="utf8")
    session.write_text(json.dumps({"active_workspace": "W", "active_repositories": {"W": str(first), "Other": str(second)}}), encoding="utf8")
    start_at(first)
    returning_refreshes_with_a_throttle(first, second)
    own_dialog_does_not_count_as_returning(first)


test(body)
