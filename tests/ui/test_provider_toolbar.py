from harness import *

git_remote = fixture / "upstream.git"
git_publisher = fixture / "publisher"
svn_publisher = fixture / "svn-publisher"
client = fixture / "client"
working_copy = fixture / "workingcopy"
NETWORK_BUTTONS = [ID.FETCH, ID.PULL, ID.PUSH, ID.UPDATE]


def version(repository, ref="HEAD"):
    return g("rev-parse", ref, cwd=repository)


def commit(repository, name):
    return git_commit(repository, name, {name + ".txt": name + "\n"})


def check_toolbar(shown):
    wait(lambda: [id for id in NETWORK_BUTTONS if visible(id)] == shown, f"toolbar shows {shown}")
    ids = [ID.ADD_REPO, ID.REFRESH] + shown
    rectangles = [bounds(id) for id in ids]
    assert all(rectangles[index][2] <= rectangles[index + 1][0] for index in range(len(rectangles) - 1)), rectangles


def pull(accept=True):
    box = open_dialog(ID.PULL, "Pull")
    answer(box, IDOK if accept else IDCANCEL)


def push():
    wait(lambda: enable(ID.PUSH), "push enabled")
    command(ID.PUSH)
    answer(dialog("Push"))


def git_toolbar_and_busy_push():
    check_toolbar([ID.FETCH, ID.PULL, ID.PUSH])
    wait(lambda: enable(ID.PULL) and enable(ID.PUSH), "tracked branch")
    command(ID.FETCH)
    wait(lambda: version(client, "origin/published") == incoming and enable(ID.REFRESH), "fetch upstream")
    assert version(client) == initial and not (client / "incoming.txt").exists()
    pull(accept=False)
    settled()
    assert version(client) == initial
    pull()
    wait(lambda: (client / "incoming.txt").exists() and version(client) == incoming and enable(ID.REFRESH), "pull")
    outgoing = commit(client, "outgoing")
    (git_remote / "hooks/pre-receive").write_bytes(b"#!/bin/sh\ntouch toolbar-busy\nwhile test ! -f allow-push; do sleep 0.1; done\n")
    push()
    wait(lambda: (git_remote / "toolbar-busy").exists() and "Pushing" in status(), "slow push progress")
    assert not any(enable(id) for id in [ID.REFRESH, ID.FETCH, ID.PULL, ID.PUSH, ID.CHANGES, ID.COMMIT])
    assert enable(ID.WORKSPACE) and enable(ID.REPOSITORIES) and visible(ID.CHANGES)
    choose(ID.REPOSITORIES, 1)
    ready(working_copy.name, 1)
    check_toolbar([ID.UPDATE])
    assert "Pushing" in status() and client.name in status() and enable(ID.UPDATE)
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty", "empty workspace")
    check_toolbar([])
    assert "Pushing" in status() and client.name in status()
    choose(ID.WORKSPACE, 0)
    ready(working_copy.name, 1)
    check_toolbar([ID.UPDATE])
    (git_remote / "allow-push").touch()
    wait(lambda: version(git_remote, "published") == outgoing and "Pushing" not in status(), "the captured upstream was updated")
    settled()


def svn_update():
    command(ID.UPDATE)
    wait(lambda: (working_copy / "new.txt").exists() and "Update complete" in status(), "whole working copy updated")
    assert (working_copy / "local.txt").read_text() == "pending local work\n"
    write(working_copy / "conflict.txt", "local conflict\n")
    write(svn_publisher / "conflict.txt", "upstream conflict\n")
    s("commit", "-qm", "overlapping edit", cwd=svn_publisher)
    command(ID.UPDATE)
    wait(lambda: "Update finished with conflicts" in status() and enable(ID.UPDATE), "SVN conflict reported")
    assert "C " in s("status", "conflict.txt", cwd=working_copy)


def git_upstream_states():
    choose(ID.REPOSITORIES, 0)
    ready(client.name)
    check_toolbar([ID.FETCH, ID.PULL, ID.PUSH])
    g("pull", "--ff-only", cwd=git_publisher)
    remote_tip = commit(git_publisher, "remote-divergence")
    g("push", cwd=git_publisher)
    commit(client, "local-divergence")
    pull()
    wait(lambda: version(client, "HEAD~1") == remote_tip and enable(ID.PUSH), "divergent pull rebased the local commit")
    assert version(git_remote, "published") == remote_tip
    g("branch", "--unset-upstream", cwd=client)
    command(ID.REFRESH)
    wait(lambda: enable(ID.FETCH) and enable(ID.PULL) and enable(ID.PUSH) and "Ready" in status(), "no upstream")
    box = open_dialog(ID.PUSH, "Push")
    assert text(child(box, ID.FIRST_FIELD_ID + 1)) == "development"
    answer(box, IDCANCEL)
    g("branch", "--set-upstream-to=origin/published", "development", cwd=client)
    command(ID.REFRESH)
    wait(lambda: enable(ID.PULL) and enable(ID.PUSH), "upstream restored")
    g("switch", "--detach", cwd=client)
    command(ID.REFRESH)
    wait(lambda: enable(ID.FETCH) and not enable(ID.PULL) and not enable(ID.PUSH) and "Ready" in status(), "detached HEAD")


def body():
    global initial, incoming
    run("git", "init", "-q", "--bare", "-b", "published", str(git_remote))
    run("git", "clone", "-q", str(git_remote), str(git_publisher))
    initial = commit(git_publisher, "base")
    g("push", "-q", "-u", "origin", "published", cwd=git_publisher)
    run("git", "clone", "-q", str(git_remote), str(client))
    g("branch", "-m", "development", cwd=client)
    g("config", "user.name", "Test", cwd=client)
    g("config", "user.email", "test@example.invalid", cwd=client)
    incoming = commit(git_publisher, "incoming")
    g("push", "-q", cwd=git_publisher)

    svn_repository(svn_publisher, {"local.txt": "baseline\n", "conflict.txt": "baseline\n"}, "base")
    svn_repository(working_copy)
    write(working_copy / "local.txt", "pending local work\n")
    write(svn_publisher / "new.txt", "from server\n")
    s("add", "new.txt", cwd=svn_publisher)
    s("commit", "-qm", "incoming file", cwd=svn_publisher)
    library.write_text(json.dumps({"workspaces": [{"name": "Mixed", "repositories": [{"kind": "Git", "root": str(client)}, {"kind": "Svn", "root": str(working_copy)}]},
                                                  {"name": "Empty"}]}), encoding="utf-8")
    start_at(client)
    git_toolbar_and_busy_push()
    svn_update()
    git_upstream_states()


test(body)
