from harness import *


def body():
    git_repository(git)
    g("config", "core.autocrlf", "false")
    write(git / "a.txt", "one\ntwo\n")
    git_commit(git, "first")
    write(git / "a.txt", "one\nTWO\n")
    write(git / "b.txt", "new\n")
    g("add", "-N", "b.txt")
    patch = g("diff") + "\n"
    g("reset", "-q", "--hard")
    (git / "b.txt").unlink(missing_ok=True)
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)

    set_clipboard("just some text")
    click(menu_at(ID.CHANGES, mouse=True), MENU.PastePatch)
    wait(lambda: "The clipboard does not contain a patch" in status(), "clipboard text that is not a patch is refused")

    set_clipboard(patch)
    menu = menu_at(ID.CHANGES, mouse=True)
    assert labels(menu)[MENU.PastePatch] == "Apply Patch from Clipboard\tCtrl+V", labels(menu)
    click(menu, MENU.PastePatch)
    confirm(answer=IDYES)
    wait(lambda: (git / "a.txt").read_text() == "one\nTWO\n" and (git / "b.txt").is_file(), "patch from the clipboard applied")
    ready(git.name, 2)


test(body)
