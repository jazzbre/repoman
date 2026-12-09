from harness import *


def history_title():
    return label(ID.HISTORY_TITLE)


def rows():
    return count(ID.HISTORY_LIST)


def search(value):
    set_text(control(ID.HISTORY_SEARCH), value)


def counted(expected):
    def loaded():
        if history_title().endswith("+)") and enable(ID.LOAD_MORE):
            command(ID.LOAD_MORE)
            time.sleep(0.5)
            return False
        return history_title() == expected
    return loaded


def expect(description, check):
    wait(check, f"{description} (title {history_title()!r}, rows {rows()})")


def body():
    git_repository(git, {"a.txt": "1\n"}, "FIX: first needle")
    g("switch", "-qc", "side")
    write(git / "deep/path.txt", "x\n")
    g("add", ".")
    g("-c", "user.email=other@author.invalid", "commit", "-qm", "NEW: side work")
    g("switch", "-q", "main")
    git_commit(git, "UPDATE: main work", {"a.txt": "2\n"})
    g("merge", "-q", "--no-edit", "side")
    g("branch", "-d", "side")
    g("tag", "v1")
    for index in range(250):
        g("commit", "-q", "--allow-empty", "-m", f"bulk commit {index}")
    write(git / "a.txt", "stashed\n")
    g("stash", "-q")
    g("update-ref", "refs/t3/checkpoint", g("commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "t3 checkpoint"))
    total = int(g("rev-list", "--count", "HEAD"))
    workspaces(("Tests", [git]))
    start_at(git)
    settled()
    command(ID.HISTORY_PAGE_BUTTON)
    expect("default history", lambda: history_title() == "All Commits (200+)" and rows() == 200)
    command(ID.LOAD_MORE)
    expect("loaded everything", lambda: history_title() == f"All Commits ({total})")
    command(ID.SHOW_OTHER_REFS)
    expect("other refs shown", counted(f"All Commits ({total + 1})"))
    command(ID.SHOW_OTHER_REFS)
    command(ID.SHOW_STASHES)
    expect("stashes shown", counted(f"All Commits ({total + 2})"))
    command(ID.SHOW_STASHES)

    search("needle")
    expect("message search", lambda: history_title() == "All Commits · 1 found" and rows() == 1)
    search("work")
    expect("work search", lambda: history_title() == "All Commits · 2 found")
    time.sleep(0.5)
    shot(main, "history-search.png", [ID.HISTORY_TITLE, ID.HISTORY_MENU, ID.TAB_COMMIT])
    search("deep/path.txt")
    expect("path search", lambda: history_title() == "All Commits · 1 found")
    search("OTHER@author")
    expect("author email search", lambda: history_title() == "All Commits · 1 found")
    search(g("rev-parse", "--short=7", "v1"))
    expect("sha search", lambda: history_title() == "All Commits · 1 found")
    search("v1")
    expect("tag name search", lambda: "found" in history_title() and rows() >= 1)
    search("bulk")
    expect("paged search", lambda: history_title() == "All Commits · 200+ found" and rows() == 200)
    command(ID.LOAD_MORE)
    expect("more matches", lambda: history_title() == "All Commits · 250 found")
    command(ID.HISTORY_REGEX)
    search("^(FIX|NEW):")
    expect("regex search", lambda: history_title() == "All Commits · 2 found")
    search("(")
    expect("invalid regex", lambda: "Invalid search pattern" in status())
    command(ID.HISTORY_REGEX)
    search("")
    command(ID.FIRST_PARENT)
    expect("first parent hides side commit", counted(f"All Commits ({total - 1})"))
    wait(lambda: saved_library().get("history", {}).get("first_parent") is True, "first parent saved")
    search("side work")
    expect("first parent search", lambda: history_title() == "All Commits · 0 found")
    command(ID.FIRST_PARENT)
    expect("side commit back", lambda: history_title() == "All Commits · 1 found")
    search("")
    wait(lambda: "history" not in saved_library(), "default history options dropped from the library")


test(body)
