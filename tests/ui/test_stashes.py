from harness import *

MESSAGE, UNTRACKED, KEEP_STAGED = ID.FIRST_FIELD_ID, ID.FIRST_FIELD_ID + 1, ID.FIRST_FIELD_ID + 2


def stashes():
    return run("git", "stash", "list", "--format=%gs", cwd=git, check=False).splitlines()


def stash_menu(message):
    filter_references(message)
    for row in reversed(range(1, reference_rows())):
        try:
            menu = branch_menu(message, row)
        except AssertionError:
            continue
        if MENU.StashPop in menu[2]:
            return menu
        dismiss_menu()
    raise AssertionError(f"no stash row for {message}")


def fill_stash_form(message, untracked=None, keep_staged=None):
    box = dialog("Stash")
    set_text(child(box, MESSAGE), message)
    if untracked is not None:
        set_checked(box, UNTRACKED, untracked)
    if keep_staged is not None:
        set_checked(box, KEEP_STAGED, keep_staged)
    answer(box)


def refresh(changes):
    command(ID.REFRESH)
    ready(git.name, changes)


def body():
    git_repository(git, {"a.txt": "a\n", "b.txt": "b\n"})
    write(git / "a.txt", "a staged\n")
    g("add", "a.txt")
    write(git / "b.txt", "b working\n")
    write(git / "c.txt", "c untracked\n")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 3)

    press(ID.STASH)
    fill_stash_form("first", untracked=True)
    ready(git.name, 0)
    assert stashes() == ["On main: first"], stashes()
    assert not (git / "c.txt").exists()

    click(stash_menu("first"), MENU.StashRename)
    box = dialog("Rename stash")
    assert label_of(child(box, MESSAGE)) == "first"
    set_text(child(box, MESSAGE), "renamed")
    answer(box)
    wait(lambda: stashes() == ["renamed"], f"stash renamed, {stashes()}")

    click(stash_menu("renamed"), MENU.StashApply)
    ready(git.name, 3)
    assert g("diff", "--cached", "--name-only") == "a.txt", "apply restores the staged file"
    assert (git / "c.txt").exists() and stashes() == ["renamed"]

    g("reset", "-q", "--hard")
    g("clean", "-qfd")
    refresh(0)
    click(stash_menu("renamed"), MENU.StashPop)
    ready(git.name, 3)
    wait(lambda: stashes() == [], "pop removes the stash")
    assert g("diff", "--cached", "--name-only") == "a.txt"

    command(ID.LOCAL_PAGE)
    click(file_menu("b.txt"), MENU.StashFiles)
    fill_stash_form("only b", untracked=False)
    ready(git.name, 2)
    assert stashes() == ["On main: only b"], stashes()
    assert g("diff", "--name-only") == "" and g("diff", "--cached", "--name-only") == "a.txt"

    click(stash_menu("only b"), MENU.CopyPatch)
    wait(lambda: "b working" in clipboard(), "stash copied as a patch")

    click(stash_menu("only b"), MENU.StashDrop)
    confirm(answer=IDYES)
    wait(lambda: stashes() == [], "stash dropped")

    command(ID.SHOW_STASHES)
    press(ID.STASH)
    fill_stash_form("conflicting", untracked=False)
    ready(git.name, 1)
    command(ID.HISTORY_PAGE_BUTTON)
    select(0, ID.HISTORY_LIST)
    menu = menu_at(ID.HISTORY_LIST)
    assert MENU.StashPop in menu[2], labels(menu)
    dismiss_menu()
    command(ID.LOCAL_PAGE)

    git_commit(git, "change a", {"a.txt": "a committed\n"})
    refresh(0)
    click(stash_menu("conflicting"), MENU.StashPop)
    wait(lambda: g("diff", "--name-only", "--diff-filter=U") == "a.txt", "pop stops on the conflict")
    wait(lambda: "with conflicts" in status(), f"conflict reported, {status()!r}")
    assert stashes() == ["On main: conflicting"], "a conflicting pop keeps the stash"
    shot(main, "stash-conflict.png")


def label_of(hwnd):
    return text(hwnd)


test(body)
