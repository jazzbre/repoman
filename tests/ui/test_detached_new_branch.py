from harness import *

NAME, CHECKOUT = ID.FIRST_FIELD_ID + 1, ID.FIRST_FIELD_ID + 2


def new_branch_works_when_the_search_finds_nothing():
    command(ID.HISTORY_PAGE_BUTTON)
    settled()
    set_text(control(ID.HISTORY_SEARCH), "matches no commit")
    wait(lambda: count(ID.HISTORY_LIST) == 0, "no commits match")
    settled()
    box = open_dialog(ID.NEW_BRANCH, "New branch")
    set_text(child(box, NAME), "from-empty-search")
    set_checked(box, CHECKOUT, False)
    answer(box)
    wait(lambda: run("git", "rev-parse", "-q", "--verify", "from-empty-search", cwd=git, check=False) == g("rev-parse", "HEAD"), "branch created at HEAD")
    assert g("branch", "--show-current") == ""
    set_text(control(ID.HISTORY_SEARCH), "")
    wait(lambda: count(ID.HISTORY_LIST) == 2, "history restored")
    settled()


def new_branch_from_the_branches_heading():
    settled()
    menu = branch_menu("from-detached", 0)
    assert labels(menu)[MENU.Create] == "New Branch…", labels(menu)
    click(menu, MENU.Create)
    box = dialog("New branch")
    set_text(child(box, ID.FIRST_FIELD_ID), "from-heading")
    answer(box)
    wait(lambda: "from-heading" in g("branch", "--format=%(refname:short)").splitlines(), "branch created from the heading")


def body():
    git_commit(git_repository(git), "first", {"a.txt": "a\n"})
    head = git_commit(git, "second", {"a.txt": "b\n"})
    g("switch", "-q", "--detach")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()
    new_branch_works_when_the_search_finds_nothing()

    box = open_dialog(ID.NEW_BRANCH, "New branch")
    set_text(child(box, NAME), "from-detached")
    set_checked(box, CHECKOUT, True)
    time.sleep(0.3)
    shot(box, "new-branch-detached.png")
    answer(box)
    wait(lambda: g("branch", "--show-current") == "from-detached", "branch created and checked out")
    assert g("rev-parse", "HEAD") == head
    new_branch_from_the_branches_heading()


test(body)
