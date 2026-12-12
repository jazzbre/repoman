from harness import *


def remote_subject(remote):
    return run("git", "--git-dir", str(remote), "log", "-1", "--format=%s", "main", check=False)


def stage_and_commit(name, message, command_id=ID.COMMIT, changes=1):
    settled()
    write(git / name, message + "\n")
    g("add", name)
    command(ID.REFRESH)
    ready(git.name, changes)
    set_text(control(ID.MESSAGE), message)
    wait(lambda: enable(ID.COMMIT), "commit enabled")
    command(command_id)


def body():
    git_repository(git, {"a.txt": "a\n"})
    remote = fixture / "remote.git"
    run("git", "init", "-q", "--bare", str(remote))
    g("remote", "add", "origin", str(remote))
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)

    command(ID.PUSH_AFTER_COMMIT)
    wait(lambda: saved_library().get("commit", {}).get("push_after_commit") is True, "push after commit saved")
    stage_and_commit("b.txt", "first push")
    wait(lambda: remote_subject(remote) == "first push", "commit pushed")
    wait(lambda: "Pushed main to origin" in status(), status())
    assert g("rev-parse", "--abbrev-ref", "@{u}") == "origin/main", "upstream set on first push"
    shot(main, "commit-push.png", [ID.MESSAGE, ID.COMMIT])

    command(ID.PUSH_AFTER_COMMIT)
    wait(lambda: saved_library().get("commit", {}).get("push_after_commit") is not True, "push after commit off")
    stage_and_commit("c.txt", "local only")
    wait(lambda: g("log", "-1", "--format=%s") == "local only", "committed")
    time.sleep(0.5)
    assert remote_subject(remote) == "first push", "toggle off commits without pushing"

    stage_and_commit("d.txt", "shortcut push", ID.COMMIT_AND_PUSH)
    wait(lambda: remote_subject(remote) == "shortcut push", "Ctrl+Alt+Enter commits and pushes")

    g("remote", "set-url", "origin", str(fixture / "missing.git"))
    command(ID.PUSH_AFTER_COMMIT)
    stage_and_commit("e.txt", "push fails")
    wait(lambda: g("log", "-1", "--format=%s") == "push fails", "commit kept when the push fails")
    wait(lambda: "failed" in status() and label(ID.MESSAGE) == "", f"push error shown and draft cleared, {status()!r}")


test(body)
