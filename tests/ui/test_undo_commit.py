from harness import *


def git_here(repository, *args):
    return run("git", *args, cwd=repository)


def commit_count(repository):
    try:
        return int(git_here(repository, "rev-list", "--count", "HEAD"))
    except Exception:
        return 0


def history_menu(row):
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) > row, "history rows")
    settled()
    set_item_state(ID.HISTORY_LIST, -1, 0, 0x3)
    set_item_state(ID.HISTORY_LIST, row, 0x3, 0x3)
    time.sleep(0.3)
    settled()
    return menu_at(ID.HISTORY_LIST)


def clear_draft_and_close():
    set_text(control(ID.MESSAGE), "")
    set_text(control(ID.DESCRIPTION), "")
    close()


def back_to_local_changes():
    command(ID.LOCAL_PAGE)
    settled()


def undo_restores_changes_and_message():
    repository = git_repository(fixture / "Undo", {"first.txt": "one\n"}, "First")
    write(repository / "second.txt", "two\n")
    git_here(repository, "add", "-A")
    git_here(repository, "commit", "-q", "-m", "Second subject\n\nSecond body")
    workspaces(("W", [repository]))
    start_at(repository)

    menu = history_menu(1)
    assert MENU.UndoCommit not in labels(menu), "only the HEAD commit can be undone"
    dismiss_menu()

    menu = history_menu(0)
    assert labels(menu)[MENU.UndoCommit] == "Undo Commit", labels(menu)
    time.sleep(0.3)
    shot(menu[0], "undo-commit-menu.png")
    click(menu, MENU.UndoCommit)
    wait(lambda: commit_count(repository) == 1, "the last commit is undone")
    assert git_here(repository, "diff", "--cached", "--name-only") == "second.txt", "its changes stay staged"
    back_to_local_changes()
    wait(lambda: text(control(ID.MESSAGE)) == "Second subject", "the subject returns to the commit box")
    assert text(control(ID.DESCRIPTION)) == "Second body", text(control(ID.DESCRIPTION))

    set_text(control(ID.MESSAGE), "Kept draft")
    git_here(repository, "commit", "-q", "-m", "Again")
    command(ID.REFRESH)
    settled()
    click(history_menu(0), MENU.UndoCommit)
    wait(lambda: commit_count(repository) == 1, "undo again")
    back_to_local_changes()
    time.sleep(0.8)
    assert text(control(ID.MESSAGE)) == "Kept draft", "a draft being written is not replaced"
    clear_draft_and_close()


def pushed_commit_asks_first():
    remote = fixture / "remote.git"
    run("git", "init", "-q", "--bare", str(remote))
    repository = git_repository(fixture / "Pushed", {"a.txt": "a\n"}, "Base")
    git_commit(repository, "Published", {"b.txt": "b\n"})
    git_here(repository, "remote", "add", "origin", str(remote))
    git_here(repository, "push", "-q", "-u", "origin", "main")
    workspaces(("W", [repository]))
    start_at(repository)

    menu = history_menu(0)
    assert labels(menu)[MENU.UndoCommit] == "Undo Commit…", labels(menu)
    click(menu, MENU.UndoCommit)
    confirm(answer=IDNO)
    time.sleep(0.5)
    assert commit_count(repository) == 2, "cancel keeps the pushed commit"
    click(history_menu(0), MENU.UndoCommit)
    confirm(answer=IDYES)
    wait(lambda: commit_count(repository) == 1, "confirmed undo of a pushed commit")
    back_to_local_changes()
    wait(lambda: text(control(ID.MESSAGE)) == "Published", "the pushed commit's message returns")
    clear_draft_and_close()


def first_commit_can_be_undone():
    repository = git_repository(fixture / "Root", {"only.txt": "only\n"}, "Only commit")
    workspaces(("W", [repository]))
    start_at(repository)
    click(history_menu(0), MENU.UndoCommit)
    wait(lambda: commit_count(repository) == 0, "the branch has no commits left")
    assert git_here(repository, "diff", "--cached", "--name-only") == "only.txt", "the file stays staged"
    back_to_local_changes()
    wait(lambda: text(control(ID.MESSAGE)) == "Only commit", "the first commit's message returns")
    set_text(control(ID.MESSAGE), "")


def body():
    undo_restores_changes_and_message()
    pushed_commit_asks_first()
    first_commit_can_be_undone()


test(body)
