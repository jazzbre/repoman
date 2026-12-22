from harness import *

URL = ID.FIRST_FIELD_ID + 1


def body():
    repository = svn_repository(files={"a.txt": "base\n"})
    run("svn", "update", "-q", cwd=repository)
    moved, other = fixture / "moved store", fixture / "other store"
    shutil.copytree(store, moved)
    run("svnadmin", "create", str(other))
    workspaces(("S", [repository]))
    start_at(repository)
    ready(repository.name, 0)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) == 1, "history before the move")
    current = lambda: run("svn", "info", "--show-item", "url", cwd=repository)
    box = edit_url("Edit Repository URL…", "Edit repository URL")
    assert text(child(box, URL)) == store.as_uri()
    shot(box, "edit-urls-svn.png")
    set_text(child(box, URL), other.as_uri())
    answer(box)
    wait(lambda: "uuid" in status().lower(), f"a different repository is refused, {status()!r}")
    assert current() == store.as_uri()
    command(ID.REFRESH)
    ready(repository.name, 0)
    box = edit_url("Edit Repository URL…", "Edit repository URL")
    set_text(child(box, URL), moved.as_uri())
    answer(box)
    wait(lambda: current() == moved.as_uri(), "working copy points to the moved repository")
    ready(repository.name, 0)
    run("svn", "mkdir", "-q", "-m", "only in the new place", moved.as_uri() + "/later")
    command(ID.REFRESH)
    wait(lambda: count(ID.HISTORY_LIST) == 2, "history read from the new address")


test(body)
