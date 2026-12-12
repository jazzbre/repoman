from harness import *


def body():
    git_repository(git)
    g("config", "core.autocrlf", "false")
    first = git_commit(git, "c1", {"a.txt": "one\ntwo\n"})
    second = git_commit(git, "c2", {"a.txt": "one\nTWO\n"})
    write(git / "a.txt", "one\nTWO\nthree\n")
    svn_repository(svn, {"s.txt": "alpha\n"})
    write(svn / "s.txt", "alpha\nbeta\n")
    workspaces(("Tests", [git, svn]))
    start_at(git)
    ready(git.name, 1)

    click(file_menu("a.txt"), MENU.Blame)
    wait(lambda: f"{first[:8]}" in diff_text() and "│ one" in diff_text(), "blame of the working file")
    lines = diff_text().splitlines()
    assert lines[1].startswith(second[:8]) and lines[1].endswith("│ TWO"), lines
    assert lines[2].startswith("--------") and lines[2].endswith("│ three"), lines
    shot(main, "blame.png", [ID.DIFF])

    menu = diff_menu_at_line(0)
    assert labels(menu)[MENU.BlameCommit] == f"Show Commit {first[:8]} in History", labels(menu)
    click(menu, MENU.BlameCommit)
    wait(lambda: "c1" in label(ID.REVISION_SUMMARY) and first in label(ID.REVISION_SUMMARY), "blamed commit opened in History")

    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) == 2, "history")
    select(0, ID.HISTORY_LIST)
    settled()
    command(ID.TAB_CHANGES)
    wait(lambda: count(ID.REVISION_FILES) == 1, "changed file of c2")
    focus_row(0, ID.REVISION_FILES)
    click(menu_at(ID.REVISION_FILES), MENU.Blame)
    wait(lambda: f"{second[:8]}" in diff_text() and diff_text().splitlines()[-1].endswith("│ TWO"), "blame of a historical file")

    choose(ID.REPOSITORIES, 1)
    ready(svn.name, 1)
    click(file_menu("s.txt"), MENU.Blame)
    wait(lambda: diff_text().startswith("r1") and "│ alpha" in diff_text(), "SVN blame")


test(body)
