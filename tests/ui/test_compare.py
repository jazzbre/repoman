from harness import *


def select_history_rows(*rows):
    select(rows[0], ID.HISTORY_LIST)
    set_item_state(ID.HISTORY_LIST, -1, 0, 0x3)
    for row in rows[1:]:
        set_item_state(ID.HISTORY_LIST, row, 0x2, 0x2)
    set_item_state(ID.HISTORY_LIST, rows[0], 0x3, 0x3)
    settled()


def history_rows():
    rows = {}
    for row in range(count(ID.HISTORY_LIST)):
        select(row, ID.HISTORY_LIST)
        settled()
        summary = wait(lambda: label(ID.REVISION_SUMMARY), "commit details")
        rows[next(subject for subject in ("c0", "c1", "c2", "c3", "f1") if f"\n{subject}" in summary or summary.endswith(subject))] = row
    return rows


def compared_files(expected, description):
    wait(lambda: label(ID.TAB_CHANGES) == "Comparison" and count(ID.REVISION_FILES) == expected, description)


def git_compare():
    git_repository(git, {"a.txt": "0\n"}, "c0")
    g("branch", "feature")
    git_commit(git, "c1", {"a.txt": "1\n"})
    git_commit(git, "c2", {"b.txt": "c2\n"})
    git_commit(git, "c3", {"c.txt": "c3\n"})
    g("switch", "-q", "feature")
    git_commit(git, "f1", {"f.txt": "f\n"})
    g("switch", "-q", "main")
    svn_repository(svn, {"a.txt": "r1\n"})
    for name in ("b", "c"):
        write(svn / f"{name}.txt", name + "\n")
        run("svn", "add", "-q", f"{name}.txt", cwd=svn)
        run("svn", "commit", "-qm", f"add {name}", cwd=svn)
    run("svn", "update", "-q", cwd=svn)
    workspaces(("Tests", [git, svn]))
    start_at(git)
    ready(git.name, 0)

    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) == 5, "history of both branches")
    rows = history_rows()
    command(ID.TAB_CHANGES)
    select_history_rows(rows["c3"], rows["c1"])
    compared_files(2, "two selected commits are compared")
    wait(lambda: "+c2" in diff_text(), "comparison diff shown")
    shot(main, "compare-commits.png")

    select(rows["c2"], ID.HISTORY_LIST)
    wait(lambda: label(ID.TAB_CHANGES) == "Changes" and count(ID.REVISION_FILES) == 1, "one commit shows its own changes")

    write(git / "a.txt", "local\n")
    select(rows["c0"], ID.HISTORY_LIST)
    settled()
    click(menu_at(ID.HISTORY_LIST), MENU.CompareLocal)
    compared_files(3, "commit compared with the working tree")
    wait(lambda: "+local" in diff_text(), "working tree diff shown")

    click(branch_menu("feature"), MENU.CompareCurrent)
    wait(lambda: label(ID.HISTORY_TITLE) == "main...feature (4)", label(ID.HISTORY_TITLE))
    compared_files(4, "branch compared with the current branch")


def svn_compare():
    choose(ID.REPOSITORIES, 1)
    ready(svn.name, 0)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) == 3, "SVN history")
    command(ID.TAB_CHANGES)
    select_history_rows(0, 2)
    compared_files(2, "two SVN revisions are compared")
    wait(lambda: "+b" in diff_text(), "SVN comparison diff shown")


def body():
    git_compare()
    svn_compare()


test(body)
