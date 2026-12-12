from harness import *

NAME, CHECKOUT = ID.FIRST_FIELD_ID + 1, ID.FIRST_FIELD_ID + 2


def body():
    git_repository(git, {"a.txt": "one\n"}, "one")
    git_commit(git, "two", {"a.txt": "two\n"})
    lost = git_commit(git, "three", {"a.txt": "three\n"})
    g("reset", "-q", "--hard", "HEAD~2")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)

    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: label(ID.HISTORY_TITLE) == "All Commits (1)", "the lost commit is not in the history")
    command(ID.REFLOG_PAGE)
    wait(lambda: label(ID.HISTORY_TITLE) == "Reflog (4)", label(ID.HISTORY_TITLE))
    select(1, ID.HISTORY_LIST)
    settled()
    wait(lambda: "commit: three" in text(control(ID.REVISION_SUMMARY)) and lost in text(control(ID.REVISION_SUMMARY)), "reflog entry details")
    shot(main, "reflog.png")

    click(menu_at(ID.HISTORY_LIST), MENU.BranchHere)
    box = dialog("New branch")
    set_text(child(box, NAME), "rescued")
    set_checked(box, CHECKOUT, False)
    answer(box)
    wait(lambda: run("git", "rev-parse", "--verify", "-q", "rescued", cwd=git, check=False) == lost, "lost commit recovered from the reflog")
    assert label(ID.HISTORY_TITLE).startswith("Reflog")

    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: label(ID.HISTORY_TITLE) == "All Commits (3)", label(ID.HISTORY_TITLE))


test(body)
