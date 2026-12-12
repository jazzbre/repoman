from harness import *


def git_here(repository, *args):
    return run("git", *args, cwd=repository)


def key_on_file(path, code, id=ID.CHANGES):
    settled()
    names = paths(id)
    assert path in names, (path, names)
    select(names.index(path), id)
    key(control(id), code)


def git_keys():
    repository = git_repository(fixture / "Keys", {"tracked.txt": "base\n", "kept.txt": "base\n"})
    write(repository / "tracked.txt", "changed\n")
    write(repository / "kept.txt", "changed\n")
    write(repository / "fresh.txt", "new\n")
    workspaces(("W", [repository]))
    start_at(repository)
    ready("Keys", 3)

    key_on_file("tracked.txt", VK.RETURN)
    wait(lambda: git_here(repository, "diff", "--cached", "--name-only") == "tracked.txt", "Enter stages the file")
    key_on_file("tracked.txt", VK.RETURN, ID.STAGED)
    wait(lambda: git_here(repository, "diff", "--cached", "--name-only") == "", "Enter unstages the file")

    key_on_file("fresh.txt", VK.DELETE)
    confirm("Delete files", IDCANCEL)
    assert (repository / "fresh.txt").exists(), "cancel keeps the file"
    key_on_file("fresh.txt", VK.DELETE)
    confirm("Delete files")
    wait(lambda: not (repository / "fresh.txt").exists(), "Delete removes an untracked file")

    key_on_file("tracked.txt", VK.DELETE)
    confirm("Discard unstaged changes")
    wait(lambda: (repository / "tracked.txt").read_text() == "base\n", "Delete discards a modified file")

    settled()
    menu = file_menu("kept.txt")
    assert labels(menu)[MENU.DeleteFromDisk] == "Delete…", labels(menu)
    click(menu, MENU.DeleteFromDisk)
    confirm("Delete files")
    wait(lambda: not (repository / "kept.txt").exists(), "the file menu deletes a tracked file")
    wait(lambda: "D kept.txt" in git_here(repository, "status", "--short"), "Git sees the deletion")
    close()


def svn_keys():
    repository = svn_repository(files={"a.txt": "base\n"})
    write(repository / "a.txt", "changed\n")
    workspaces(("S", [repository]))
    start_at(repository)
    ready(repository.name, 1)
    key_on_file("a.txt", VK.RETURN)
    time.sleep(0.5)
    assert (repository / "a.txt").read_text() == "changed\n", "Enter has nothing to do for a modified SVN file"
    key_on_file("a.txt", VK.DELETE)
    confirm("Revert changes")
    wait(lambda: (repository / "a.txt").read_text() == "base\n", "Delete reverts in SVN")


def body():
    git_keys()
    svn_keys()


test(body)
