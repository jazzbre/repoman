from harness import *


def last_message():
    return g("log", "-1", "--format=%B")


def commit_count():
    return int(g("rev-list", "--count", "HEAD"))


def body():
    git_repository(git, {"a.txt": "a\n"}, "first subject\n\nfirst body")
    remote = fixture / "remote.git"
    run("git", "init", "-q", "--bare", str(remote))
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)

    set_text(control(ID.MESSAGE), "my draft")
    command(ID.AMEND)
    wait(lambda: label(ID.MESSAGE) == "first subject" and label(ID.DESCRIPTION) == "first body", "last message loaded")
    wait(lambda: label(ID.COMMIT) == "Amend last commit" and enable(ID.COMMIT), "amend allowed with nothing staged")
    shot(main, "amend.png", [ID.MESSAGE, ID.COMMIT])
    command(ID.AMEND)
    wait(lambda: label(ID.MESSAGE) == "my draft" and label(ID.DESCRIPTION) == "", "draft restored")
    assert label(ID.COMMIT) == "Commit staged (0)"

    command(ID.AMEND)
    wait(lambda: label(ID.MESSAGE) == "first subject", "last message loaded again")
    set_text(control(ID.MESSAGE), "better subject")
    command(ID.COMMIT)
    wait(lambda: last_message() == "better subject\n\nfirst body", "message amended")
    assert commit_count() == 1
    wait(lambda: label(ID.COMMIT) == "Commit staged (0)" and label(ID.MESSAGE) == "", "amend turns off after committing")

    g("remote", "add", "origin", str(remote))
    g("push", "-q", "-u", "origin", "main")
    write(git / "a.txt", "a2\n")
    g("add", "a.txt")
    command(ID.REFRESH)
    ready(git.name, 1)
    command(ID.AMEND)
    wait(lambda: label(ID.MESSAGE) == "better subject", "message loaded for pushed commit")
    command(ID.COMMIT)
    confirm(answer=IDNO)
    time.sleep(0.5)
    assert g("diff", "--cached", "--name-only") == "a.txt", "declining keeps the commit"
    command(ID.COMMIT)
    box = wait(lambda: next((hwnd for hwnd, name in windows() if hwnd != main.handle and child(hwnd, 6)), None), "pushed warning")
    assert "already on origin/main" in text(child(box, 0xFFFF)), text(child(box, 0xFFFF))
    answer(box, IDYES)
    wait(lambda: g("diff", "--cached", "--name-only") == "" and commit_count() == 1, "staged change amended into the pushed commit")


test(body)
