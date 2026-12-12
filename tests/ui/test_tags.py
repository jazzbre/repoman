from harness import *

FIELD = ID.FIRST_FIELD_ID
NAME, MESSAGE, PUSH, REMOTE = FIELD + 1, FIELD + 2, FIELD + 3, FIELD + 4


def remote_tags(remote):
    return run("git", "--git-dir", str(remote), "tag", "--list", check=False).splitlines()


def tag_menu(name):
    filter_references(name)
    for row in reversed(range(1, reference_rows())):
        try:
            menu = branch_menu(name, row)
        except AssertionError:
            continue
        if MENU.TagPush in menu[2]:
            return menu
        dismiss_menu()
    raise AssertionError(f"no tag row for {name}")


def new_tag(name, message="", push=False):
    command(ID.HISTORY_PAGE_BUTTON)
    settled()
    select(1, ID.HISTORY_LIST)
    settled()
    click(menu_at(ID.HISTORY_LIST), MENU.TagHere)
    box = dialog("New tag")
    set_text(child(box, NAME), name)
    set_text(child(box, MESSAGE), message)
    set_checked(box, PUSH, push)
    answer(box)


def body():
    old = git_commit(git_repository(git), "old", {"a.txt": "a\n"})
    remote = fixture / "remote.git"
    run("git", "init", "-q", "--bare", str(remote))
    g("remote", "add", "origin", str(remote))
    git_commit(git, "new", {"a.txt": "b\n"})
    g("push", "-q", "-u", "origin", "main")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)

    new_tag("v1")
    wait(lambda: g("tag", "--list") == "v1", "lightweight tag created")
    assert g("rev-parse", "v1") == old and g("cat-file", "-t", "v1") == "commit"
    assert remote_tags(remote) == []

    new_tag("v2", "Release two", push=True)
    wait(lambda: remote_tags(remote) == ["v2"], "annotated tag pushed")
    assert g("cat-file", "-t", "v2") == "tag"

    click(tag_menu("v1"), MENU.TagPush)
    answer(dialog("Push tag"))
    wait(lambda: remote_tags(remote) == ["v1", "v2"], "tag pushed from the menu")

    click(tag_menu("v1"), MENU.CopyBranch)
    wait(lambda: clipboard() == "v1", "tag name copied")

    click(tag_menu("v1"), MENU.TagCheckout)
    confirm(answer=IDYES)
    wait(lambda: run("git", "symbolic-ref", "-q", "HEAD", cwd=git, check=False) == "" and g("rev-parse", "HEAD") == old, "tag checked out on a detached HEAD")

    click(tag_menu("v2"), MENU.TagDelete)
    box = dialog("Delete tag")
    set_checked(box, FIELD, True)
    answer(box)
    wait(lambda: g("tag", "--list") == "v1" and remote_tags(remote) == ["v1"], "tag deleted here and on the remote")

    g("switch", "-q", "main")
    git_commit(git, "newer", {"a.txt": "c\n"})
    g("tag", "-a", "-m", "three", "v3")
    command(ID.REFRESH)
    ready(git.name, 0)
    wait(lambda: enable(ID.PUSH), "push enabled")
    command(ID.PUSH)
    box = dialog("Push")
    set_checked(box, FIELD, True)
    answer(box)
    wait(lambda: "v3" in remote_tags(remote), "push includes annotated tags when asked")
    wait(lambda: saved_library().get("branch", {}).get("push_tags") is True, "include tags remembered")


test(body)
