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
    command(ID.NEW_WORKSPACE)
    box = dialog("New workspace")
    editor = child(box, 301)
    set_text(editor, "abc")
    send(editor, 0xB1, 2, 2)
    key(editor, 0x25)
    wait(lambda: send(editor, 0xB0, 0, 0) == 0x10001, "Left moves the edit caret")
    key(editor, VK.ESCAPE)
    wait(lambda: not u.IsWindow(box), "Escape cancels workspace creation")

    key_on_file("tracked.txt", VK.RETURN)
    wait(lambda: git_here(repository, "diff", "--cached", "--name-only") == "tracked.txt", "Enter stages the file")
    key_on_file("tracked.txt", VK.RETURN, ID.STAGED)
    wait(lambda: git_here(repository, "diff", "--cached", "--name-only") == "", "Enter unstages the file")

    key_on_file("fresh.txt", VK.DELETE)
    box = dialog("Delete files")
    key(child(box, IDCANCEL), VK.RETURN)
    wait(lambda: not u.IsWindow(box), "Enter on Cancel keeps the file")
    assert (repository / "fresh.txt").exists(), "cancel keeps the file"
    key_on_file("fresh.txt", VK.DELETE)
    confirm("Delete files")
    wait(lambda: not (repository / "fresh.txt").exists(), "Delete removes an untracked file")

    for finish in [VK.ESCAPE, VK.RETURN]:
        key_on_file("tracked.txt", VK.DELETE)
        box = dialog("Discard unstaged changes")
        cancel, discard = child(box, IDCANCEL), child(box, IDOK)
        focused = lambda button: send(button, 0xF2, 0, 0) & 8  # BM_GETSTATE, BST_FOCUS
        wait(lambda: focused(cancel), "Discard defaults to Cancel")
        key(cancel, 0x25)
        wait(lambda: focused(discard), "Left selects Confirm")
        key(discard, 0x27)
        wait(lambda: focused(cancel), "Right selects Cancel")
        key(cancel, 0x25)
        wait(lambda: focused(discard), "Confirm focused")
        key(discard, finish)
        wait(lambda: not u.IsWindow(box), "keyboard dismisses Discard")
        if finish == VK.ESCAPE:
            assert (repository / "tracked.txt").read_text() == "changed\n"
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
