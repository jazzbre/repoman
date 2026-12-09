from harness import *

LOG_TEXT = 301


def open_log():
    box = dialog("Activity")
    wait(lambda: "Commands, newest first" in text(child(box, LOG_TEXT)), "log text")
    return box


def body():
    git_repository(git, {"a.txt": "one\n"})
    g("remote", "add", "origin", str(fixture / "missing-remote.git"))
    workspaces(("Tests", [git]))
    start_at(git)
    settled()
    command(ID.FETCH)
    wait(lambda: "failed" in status(), "fetch fails")
    settled()

    command(ID.ACTIVITY_LOG)
    box = open_log()
    report = text(child(box, LOG_TEXT))
    assert "git --literal-pathspecs --no-pager" in report and "status" in report, report[:2000]
    assert "fetch" in report and "exit 128" in report and "missing-remote.git" in report, report[:2000]
    assert report.index("fetch") < report.rindex("status --porcelain"), "newest first"
    time.sleep(0.3)
    shot(box, "activity-log.png")

    write(git / "b.txt", "two\n")
    command(ID.REFRESH)
    wait(lambda: label(ID.LOCAL_PAGE) == "Local Changes (1)", "main window still works while the log is open")
    answer(box, IDCANCEL)

    command(ID.STATUS)
    box = open_log()
    answer(box, IDCANCEL)


test(body)
