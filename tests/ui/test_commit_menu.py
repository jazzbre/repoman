from harness import *

NAME, CHECKOUT = ID.FIRST_FIELD_ID + 1, ID.FIRST_FIELD_ID + 2


def older_commit_menu():
    command(ID.HISTORY_PAGE_BUTTON)
    settled()
    wait(lambda: count(ID.HISTORY_LIST) == 2, "history rows")
    select(1, ID.HISTORY_LIST)
    settled()
    return menu_at(ID.HISTORY_LIST)


def new_branch_here(name, checkout):
    click(older_commit_menu(), MENU.BranchHere)
    box = dialog("New branch")
    set_text(child(box, NAME), name)
    set_checked(box, CHECKOUT, checkout)
    answer(box)


def body():
    old = git_commit(git_repository(git), "old subject", {"a.txt": "a\n"})
    git_commit(git, "new subject", {"a.txt": "b\n"})
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)

    new_branch_here("from-old", False)
    wait(lambda: run("git", "rev-parse", "--verify", "-q", "from-old", cwd=git, check=False) == old, "branch created at the older commit")
    assert g("branch", "--show-current") == "main"

    new_branch_here("checked-out", True)
    wait(lambda: g("branch", "--show-current") == "checked-out", "branch checked out")
    assert g("rev-parse", "HEAD") == old

    click(older_commit_menu(), MENU.CopyInfo)
    wait(lambda: old in clipboard() and "old subject" in clipboard() and "Author: Test <test@example.invalid>" in clipboard(), f"info copied, {clipboard()!r}")


test(body)
