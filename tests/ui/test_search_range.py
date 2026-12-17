from harness import *

LOADED, LAST_THOUSAND, LAST_TEN_THOUSAND, LAST_MONTH, LAST_YEAR, ALL = range(ID.SEARCH_RANGE_FIRST, ID.SEARCH_RANGE_FIRST + 6)
OLD_DATE = "2020-01-15T12:00:00"


def history_title():
    return label(ID.HISTORY_TITLE)


def expect(description, check):
    wait(check, f"{description} (title {history_title()!r})")


def old_commit(message):
    env["GIT_COMMITTER_DATE"] = OLD_DATE
    try:
        g("commit", "-q", "--allow-empty", "--date", OLD_DATE, "-m", message)
    finally:
        del env["GIT_COMMITTER_DATE"]


def body():
    git_repository(git)
    old_commit("needle from long ago")
    git_commit(git, "needle from today")
    git_commit(git, "add pricing", {"code.c": "int Price = 5; // (sale)\n"})
    svn_repository(svn, {"a.txt": "1\n"}, "needle in the first revision")
    for index in range(2, 5):
        write(svn / "a.txt", f"{index}\n")
        s("commit", "-qm", f"revision {index}")
    s("update", "-q")
    workspaces(("Tests", [git, svn]))
    start_at(git)
    settled()

    command(ID.HISTORY_PAGE_BUTTON)
    set_text(control(ID.HISTORY_SEARCH), "needle")
    expect("all history", lambda: history_title() == "All Commits · 2 found")
    command(LAST_YEAR)
    expect("last year skips the old commit", lambda: history_title().startswith("All Commits · 1 found · back to 20"))
    wait(lambda: saved_library().get("history", {}).get("search_range") == "LastYear", "range saved")
    shot(main, "search-range.png", [ID.HISTORY_TITLE, ID.HISTORY_SEARCH])
    command(LOADED)
    expect("loaded commits", lambda: history_title() == "All Commits · 2 found · back to 2020-01-15")
    command(ALL)
    expect("all history again", lambda: history_title() == "All Commits · 2 found")
    set_text(control(ID.HISTORY_SEARCH), "price = 5; // (sale)")
    expect("the message search misses code", lambda: history_title() == "All Commits · 0 found")
    command(ID.SEARCH_CONTENTS)
    expect("file contents found literally", lambda: history_title() == "All Commits · 1 found")
    assert "add pricing" in label(ID.REVISION_SUMMARY) or count(ID.HISTORY_LIST) == 1
    wait(lambda: saved_library().get("history", {}).get("search_contents") is True, "content search saved")
    command(ID.SEARCH_CONTENTS)
    expect("message search again", lambda: history_title() == "All Commits · 0 found")
    command(LOADED)

    choose(ID.REPOSITORIES, 1)
    ready(svn.name)
    settled()
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: visible(ID.HISTORY_MENU), "history options available for SVN")
    set_text(control(ID.HISTORY_SEARCH), "needle")
    expect("SVN loaded revisions", lambda: history_title() == "All Revisions · 1 found · back to r1")
    command(LAST_THOUSAND)
    expect("SVN last 1,000 revisions", lambda: history_title() == "All Revisions · 1 found · back to r1")
    command(LAST_MONTH)
    expect("SVN last 30 days", lambda: history_title() == "All Revisions · 1 found · back to r1")
    command(ALL)
    expect("SVN all history", lambda: history_title() == "All Revisions · 1 found")
    wait(lambda: "history" not in saved_library(), "default range dropped from the library")


test(body)
