from harness import *

FIELD = ID.FIRST_FIELD_ID
NAME, URL, FETCH, PUSH = FIELD, FIELD + 1, FIELD + 2, FIELD + 3
REMOTES_HEADER, FIRST_REMOTE, SECOND_REMOTE = 2, 3, 4


def remote_menu(row):
    command(ID.REFRESH)
    settled()
    set_text(control(ID.REF_FILTER), "")
    focus_row(row)
    return menu_at(ID.REFS)


def remote_branches():
    return g("branch", "-r", "--format=%(refname:short)").splitlines()


def body():
    git_commit(git_repository(git), "first", {"a.txt": "a\n"})
    origin = fixture / "origin.git"
    moved = fixture / "moved.git"
    upstream = fixture / "upstream.git"
    for bare in (origin, moved):
        run("git", "init", "-q", "--bare", str(bare))
    run("git", "clone", "-q", "--bare", str(git), str(upstream))
    run("git", "--git-dir", str(upstream), "branch", "old", "main")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)

    wait(lambda: enable(ID.PUSH), "push offered without a remote")
    command(ID.PUSH)
    box = dialog("Add remote")
    assert text(child(box, NAME)) == "origin"
    assert checked(box, FETCH) and checked(box, PUSH)
    set_text(child(box, URL), str(origin))
    shot(box, "remotes-add-on-push.png")
    answer(box)
    wait(lambda: run("git", "--git-dir", str(origin), "branch", "--format=%(refname:short)", check=False) == "main", "first push went to the new remote")
    wait(lambda: run("git", "rev-parse", "--abbrev-ref", "main@{u}", cwd=git, check=False) == "origin/main", "upstream set by the first push")

    menu = remote_menu(REMOTES_HEADER)
    assert set(menu[2]) == {MENU.RemoteAdd}, menu[2]
    click(menu, MENU.RemoteAdd)
    box = dialog("Add remote")
    assert text(child(box, NAME)) == "" and checked(box, FETCH)
    set_text(child(box, NAME), "upstream")
    set_text(child(box, URL), str(upstream))
    answer(box)
    wait(lambda: {"upstream/main", "upstream/old"} <= set(remote_branches()), "new remote fetched")

    menu = remote_menu(FIRST_REMOTE)
    assert {MENU.RemoteFetch, MENU.RemotePrune, MENU.RemoteEditUrl, MENU.RemoteRename, MENU.RemoteRemove, MENU.CopyBranch} <= set(menu[2]), menu[2]
    shot(popup(), "remotes-menu.png")
    click(menu, MENU.CopyBranch)
    wait(lambda: clipboard() == str(origin), "remote URL copied")

    click(remote_menu(FIRST_REMOTE), MENU.RemoteEditUrl)
    box = dialog("Edit remote URL")
    assert text(child(box, URL)) == str(origin)
    set_text(child(box, URL), str(moved))
    answer(box)
    wait(lambda: g("remote", "get-url", "origin") == str(moved), "remote URL changed")

    click(remote_menu(FIRST_REMOTE), MENU.RemoteRename)
    box = dialog("Rename remote")
    set_text(child(box, FIELD), "primary")
    answer(box)
    wait(lambda: g("remote").splitlines() == ["primary", "upstream"], "remote renamed")

    run("git", "--git-dir", str(upstream), "branch", "-D", "old")
    run("git", "--git-dir", str(upstream), "branch", "newer", "main")
    click(remote_menu(SECOND_REMOTE), MENU.RemotePrune)
    wait(lambda: "upstream/old" not in remote_branches(), "stale branch pruned")
    assert "upstream/newer" not in remote_branches()

    click(remote_menu(SECOND_REMOTE), MENU.RemoteFetch)
    wait(lambda: "upstream/newer" in remote_branches(), "remote fetched from its menu")

    settled()
    for remote in (moved, upstream):
        g("push", "-q", str(remote), "main:refs/heads/shared")
    command(ID.FETCH)
    wait(lambda: {"primary/shared", "upstream/shared"} <= set(remote_branches()), "every remote fetched from the toolbar")
    settled()
    g("remote", "set-url", "primary", str(fixture / "missing.git"))
    g("push", "-q", str(upstream), "main:refs/heads/later")
    command(ID.FETCH)
    wait(lambda: "Fetching failed" in status() and "upstream/later" in remote_branches(), f"a dead remote leaves the others fetched, {status()!r}")
    g("remote", "set-url", "primary", str(moved))

    click(remote_menu(SECOND_REMOTE), MENU.RemoteRemove)
    confirm(answer=IDYES)
    wait(lambda: g("remote").splitlines() == ["primary"], "remote removed")
    assert not any(branch.startswith("upstream/") for branch in remote_branches())

    settled()
    initial_rows = reference_rows()
    g("remote", "add", "upstream", str(upstream))
    menu = remote_menu(SECOND_REMOTE)
    assert labels(menu)[MENU.RemoteFetch] == "Fetch upstream"
    assert reference_rows() == initial_rows + 1
    click(menu, MENU.RemoteFetch)
    wait(lambda: "upstream/main" in remote_branches(), "fetched the empty remote")
    settled()
    assert reference_rows() == initial_rows + 1, "duplicate remote after first fetch"
    g("remote", "remove", "upstream")

    g("switch", "-q", "-c", "feature/new")
    command(ID.REFRESH)
    settled()
    wait(lambda: enable(ID.PUSH), "push offered for a branch without an upstream")
    command(ID.PUSH)
    box = dialog("Push")
    options, selected = combo_items(box, FIELD)
    assert options == ["primary"] and selected == 0, options
    assert text(child(box, FIELD + 1)) == "feature/new"
    set_text(child(box, FIELD + 1), "feature/published")
    shot(box, "remotes-publish-branch.png")
    answer(box)
    wait(lambda: run("git", "rev-parse", "--abbrev-ref", "feature/new@{u}", cwd=git, check=False) == "primary/feature/published", f"new branch published with an upstream, {status()!r}")
    assert run("git", "--git-dir", str(moved), "rev-parse", "feature/published") == g("rev-parse", "feature/new")


test(body)
