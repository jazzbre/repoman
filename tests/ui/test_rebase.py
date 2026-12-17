from harness import *

TODO = ID.FIRST_FIELD_ID
TODO_MESSAGE = 603
LB_GETCOUNT, LB_GETTEXT, LB_SETCURSEL, LBN_SELCHANGE = 0x18B, 0x189, 0x186, 1
WM_CHAR, WM_SYSKEYDOWN = 0x102, 0x104


def subjects(revision="HEAD"):
    return g("log", "--format=%s", revision).splitlines()


def todo_rows(box):
    handle = child(box, TODO)
    rows = []
    for index in range(send(handle, LB_GETCOUNT, 0, 0)):
        buffer = c.create_unicode_buffer(512)
        send(handle, LB_GETTEXT, index, c.addressof(buffer))
        rows.append(buffer.value.split("\t")[0] + " " + buffer.value.split("   ")[-1])
    return rows


def todo_select(box, row):
    send(child(box, TODO), LB_SETCURSEL, row, 0)
    send(box, 0x111, TODO | (LBN_SELCHANGE << 16), child(box, TODO))


def history_menu(subject):
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) > 0, "history rows")
    settled()
    for row in range(count(ID.HISTORY_LIST)):
        set_item_state(ID.HISTORY_LIST, -1, 0, 0x3)
        set_item_state(ID.HISTORY_LIST, row, 0x3, 0x3)
        try:
            wait(lambda: subject in label(ID.REVISION_SUMMARY).replace("\r", "").split("\n\n")[2], "summary of " + subject, 1)
            break
        except (AssertionError, IndexError):
            continue
    else:
        raise AssertionError("no history row for " + subject)
    settled()
    return menu_at(ID.HISTORY_LIST)


def body():
    git_repository(git, {"base.txt": "base\n"}, "c1")
    origin = fixture / "origin.git"
    run("git", "init", "-q", "--bare", str(origin))
    g("remote", "add", "origin", str(origin))
    g("switch", "-q", "-c", "feature")
    for name in ("f1", "f2", "f3"):
        git_commit(git, name, {name + ".txt": name + "\n"})
    g("switch", "-q", "main")
    git_commit(git, "m1", {"m1.txt": "m1\n"})
    g("switch", "-q", "feature")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)
    settled()

    menu = branch_menu("main")
    assert labels(menu)[MENU.RebaseOnto] == "Rebase 'feature' onto main…", labels(menu)
    click(menu, MENU.RebaseOnto)
    box = dialog("Rebase")
    answer(box)
    wait(lambda: subjects() == ["f3", "f2", "f1", "m1", "c1"], "feature rebased onto main")
    settled()

    g("branch", "side", "HEAD~1")
    g("push", "-q", "origin", "feature")
    command(ID.REFRESH)
    settled()
    menu = history_menu("f1")
    assert labels(menu)[MENU.InteractiveRebase] == "Interactive Rebase 'feature' from Here…", labels(menu)
    assert MENU.RebaseOntoRevision in labels(menu), labels(menu)
    click(menu, MENU.InteractiveRebase)
    box = dialog("Interactive rebase")
    wait(lambda: todo_rows(box) == ["Pick f1", "Pick f2", "Pick f3"], "commits listed oldest first")
    assert "3 of these commits are already pushed" in descendants_text(box), descendants_text(box)

    todo_select(box, 0)
    post(child(box, TODO), WM_CHAR, ord("r"), 0)
    wait(lambda: todo_rows(box)[0] == "Reword f1", "reword chosen with a key")
    message = child(box, TODO_MESSAGE)
    wait(lambda: text(message) == "f1", "original message offered")
    send(message, 0xB1, 0, -1)
    for character in "first reworded":
        send(message, WM_CHAR, ord(character), 0)
    todo_select(box, 2)
    post(child(box, TODO), WM_CHAR, ord("f"), 0)
    wait(lambda: todo_rows(box)[2] == "Fixup f3", "fixup chosen with a key")
    todo_select(box, 1)
    post(child(box, TODO), WM_SYSKEYDOWN, VK.UP, 0x20000000)
    wait(lambda: todo_rows(box) == ["Pick f2", "Reword f1", "Fixup f3"], "f2 moved up with Alt+Up")
    set_checked(box, ID.FIRST_FIELD_ID + 2, True)
    shot(box, "rebase-interactive.png")
    answer(box)
    wait(lambda: "Rebased 3 of 3 commits." in status(), "interactive rebase finished")
    assert subjects() == ["first reworded", "f2", "m1", "c1"], subjects()
    assert g("show", "--name-only", "--format=", "HEAD").split() == ["f1.txt", "f3.txt"]
    assert subjects("side") == ["f2", "m1", "c1"], subjects("side")
    settled()

    menu = history_menu("f2")
    click(menu, MENU.InteractiveRebase)
    box = dialog("Interactive rebase")
    wait(lambda: todo_rows(box) == ["Pick f2", "Pick first reworded"], "second plan")
    todo_select(box, 0)
    post(child(box, TODO), WM_CHAR, ord("s"), 0)
    wait(lambda: todo_rows(box)[0] == "Squash f2", "squash on the first row")
    post(box, 0x111, IDOK, 0)
    alert = wait(lambda: next((hwnd for hwnd, _ in windows() if "can't be squashed" in descendants_text(hwnd)), None), "validation message")
    post(alert, 0x111, IDCANCEL, 0)
    wait(lambda: not u.IsWindow(alert), "validation message closed")
    assert u.IsWindow(box), "dialog stays open"
    answer(box, IDCANCEL)


def descendants_text(box):
    return "\n".join(text(hwnd) for hwnd in descendants(box))


test(body)
