from harness import *

TAGS, FORCE = ID.FIRST_FIELD_ID, ID.FIRST_FIELD_ID + 1


def remote_subject(origin):
    return run("git", "--git-dir", str(origin), "log", "-1", "--format=%s", "main")


def reword(subject):
    g("commit", "-q", "--amend", "-m", subject)
    command(ID.REFRESH)
    settled()


def push_dialog():
    box = open_dialog(ID.PUSH, "Push")
    wait(lambda: child(box, TAGS), "push options shown")
    return box


def body():
    git_repository(git, {"a.txt": "a\n"}, "first")
    git_commit(git, "second", {"a.txt": "b\n"})
    origin = fixture / "origin.git"
    run("git", "init", "-q", "--bare", "-b", "main", str(origin))
    g("remote", "add", "origin", str(origin))
    g("push", "-q", "-u", "origin", "main")
    git_commit(git, "third", {"a.txt": "c\n"})
    workspaces(("Tests", [git]))
    start_at(git)
    settled()

    box = push_dialog()
    assert not child(box, FORCE), "force push is only offered when the upstream has other commits"
    answer(box)
    wait(lambda: remote_subject(origin) == "third", "ordinary push")

    reword("third, reworded")
    box = push_dialog()
    assert not checked(box, FORCE), "force push starts unticked"
    assert any("origin/main has 1 commit that main doesn't" in text(handle) for handle in descendants(box)), [text(handle) for handle in descendants(box)]
    shot(box, "force-push.png")
    answer(box)
    wait(lambda: "Pull them first, or force push" in status(), status())
    assert remote_subject(origin) == "third"

    settled()
    box = push_dialog()
    set_checked(box, FORCE, True)
    answer(box)
    wait(lambda: remote_subject(origin) == "third, reworded", "force pushed")

    reword("reworded again")
    other = fixture / "other"
    run("git", "clone", "-q", str(origin), str(other))
    git_commit(other, "someone else", {"b.txt": "b\n"})
    run("git", "push", "-q", cwd=other)
    box = push_dialog()
    assert not checked(box, FORCE), "force push is not remembered"
    set_checked(box, FORCE, True)
    answer(box)
    wait(lambda: "changed since your last fetch" in status(), status())
    assert remote_subject(origin) == "someone else", "unseen commits are kept"


test(body)
