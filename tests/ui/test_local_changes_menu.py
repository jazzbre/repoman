from harness import *


def git_status(repository):
    return run("git", "--no-optional-locks", "status", "--short", "--untracked-files=all", cwd=repository)


def menu_item_enabled(menu, id):
    return not (u.GetMenuState(menu[1], id, 0) & 3)


def git_body():
    repository = git_repository(fixture / "Local", {"a.txt": "base\n", "b.txt": "base\n", ".gitignore": "*.log\n"})
    write(repository / "a.txt", "changed\n")
    write(repository / "b.txt", "staged\n")
    write(repository / "added.txt", "added\n")
    run("git", "add", "b.txt", "added.txt", cwd=repository)
    write(repository / "fresh.txt", "untracked\n")
    write(repository / "build" / "out" / "x.o", "untracked\n")
    write(repository / "kept.log", "ignored\n")
    workspaces(("W", [repository]))
    start_at(repository)
    ready("Local", 5)
    assert menu_enabled(ID.RESET_ALL_CHANGES) and menu_enabled(ID.CLEAN_UNTRACKED)

    menu = menu_at(ID.LOCAL_PAGE, mouse=True)
    assert labels(menu)[MENU.ResetAllChanges] == "Reset All Changes…", labels(menu)
    assert labels(menu)[MENU.CleanUntracked] == "Clean Untracked Files…", labels(menu)
    click(menu, MENU.CleanUntracked)
    confirm("Clean untracked files")
    wait(lambda: not (repository / "fresh.txt").exists() and not (repository / "build").exists(), "untracked files and their folders removed")
    assert (repository / "kept.log").exists() and (repository / "a.txt").read_text() == "changed\n"
    ready("Local", 3)

    menu = menu_at(ID.LOCAL_PAGE)
    assert not menu_item_enabled(menu, MENU.CleanUntracked), "nothing left to clean"
    click(menu, MENU.ResetAllChanges)
    confirm("Reset all changes")
    wait(lambda: git_status(repository) == "", "staged, unstaged and added changes reset")
    assert (repository / "a.txt").read_text() == "base\n" and not (repository / "added.txt").exists()
    assert (repository / "kept.log").exists(), "ignored files stay"
    ready("Local", 0)
    wait(lambda: not menu_enabled(ID.RESET_ALL_CHANGES) and not menu_enabled(ID.CLEAN_UNTRACKED), "nothing left to reset or clean")
    close()


def svn_body():
    repository = svn_repository(files={"a.txt": "base\n"})
    write(repository / "a.txt", "changed\n")
    write(repository / "loose.txt", "unversioned\n")
    workspaces(("S", [repository]))
    start_at(repository)
    ready(repository.name, 2)
    menu = menu_at(ID.LOCAL_PAGE)
    assert labels(menu)[MENU.CleanUntracked] == "Clean Unversioned Files…", labels(menu)
    dismiss_menu()
    command(ID.CLEAN_UNTRACKED)
    confirm("Clean unversioned files")
    wait(lambda: not (repository / "loose.txt").exists(), "unversioned file removed")
    ready(repository.name, 1)
    command(ID.RESET_ALL_CHANGES)
    confirm("Reset all changes")
    wait(lambda: (repository / "a.txt").read_text() == "base\n", "SVN changes reverted")
    ready(repository.name, 0)


def body():
    git_body()
    svn_body()


test(body)
