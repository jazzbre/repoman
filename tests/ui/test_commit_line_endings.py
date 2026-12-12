from harness import *

DESCRIPTION = "First line\r\nSecond line"


def commit_with_description(name):
    set_text(control(ID.MESSAGE), "Subject")
    set_text(control(ID.DESCRIPTION), DESCRIPTION)
    command(ID.SELECT_ALL_CHANGES)
    wait(lambda: enable(ID.COMMIT), f"commit enabled in {name}")
    command(ID.COMMIT)


def body():
    svn_repository(svn, {"a.txt": "1\n"})
    write(svn / "a.txt", "2\n")
    workspaces(("Tests", [svn]))
    start_at(svn)
    ready(svn.name, 1)
    commit_with_description(svn.name)
    wait(lambda: "Committed revision 2." in status(), f"SVN commit with a multi-line description, status {status()!r}")
    stored = s("propget", "svn:log", "--revprop", "-r", "HEAD", store.as_uri()).replace("\r\n", "\n")
    assert stored == "Subject\n\nFirst line\nSecond line", repr(stored)


test(body)
