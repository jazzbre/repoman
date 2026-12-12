from harness import *


def ignore_lines():
    return (git / ".gitignore").read_text(encoding="utf8").splitlines() if (git / ".gitignore").exists() else []


def git_ignore_rules():
    git_repository(git, {"config.ini": "base\n", "src/main.rs": "fn main() {}\n"})
    write(git / "config.ini", "local\n")
    write(git / "notes.tmp", "notes\n")
    write(git / "src/scratch.tmp", "scratch\n")
    write(git / "build/out.log", "log\n")
    svn_repository(svn, {"kept.txt": "kept\n"})
    write(svn / "trace.log", "trace\n")
    workspaces(("Tests", [git, svn]))
    start_at(git)
    ready(git.name, 4)

    menu = file_menu("notes.tmp")
    labels_by_id = {id: label for id, (_, label) in menu[2].items()}
    assert labels_by_id[MENU.Ignore] == "Ignore notes.tmp" and labels_by_id[MENU.IgnoreExtension] == "Ignore *.tmp", labels_by_id
    assert MENU.IgnoreFolder not in menu[2] and MENU.StopTracking not in menu[2], labels_by_id
    shot(popup(), "ignore-menu.png")
    click(menu, MENU.IgnoreExtension)
    wait(lambda: ignore_lines() == ["*.tmp"], "extension ignored at the root")
    wait(lambda: g("check-ignore", "src/scratch.tmp") == "src/scratch.tmp", "extension rule covers subfolders")
    ready(git.name, 3)

    menu = file_menu("build/out.log")
    assert menu[2][MENU.IgnoreFolder][1] == "Ignore Folder build/", menu[2]
    click(menu, MENU.IgnoreFolder)
    wait(lambda: ignore_lines() == ["*.tmp", "/build/"], "folder ignored")
    ready(git.name, 2)

    menu = file_menu("config.ini")
    assert MENU.StopTracking in menu[2] and MENU.Ignore not in menu[2], menu[2]
    click(menu, MENU.StopTracking)
    wait(lambda: ignore_lines() == ["*.tmp", "/build/", "/config.ini"], "tracked file ignored")
    wait(lambda: g("ls-files", "config.ini") == "" and "D  config.ini" in g("status", "--porcelain"), "file untracked")
    assert (git / "config.ini").read_text() == "local\n", "the file stays on disk"


def svn_extension_rule():
    choose(ID.REPOSITORIES, 1)
    ready(svn.name, 1)
    menu = file_menu("trace.log")
    assert MENU.StopTracking not in menu[2], menu[2]
    click(menu, MENU.IgnoreExtension)
    wait(lambda: run("svn", "propget", "svn:ignore", ".", cwd=svn, check=False).splitlines() == ["*.log"], "SVN extension ignored")


def body():
    git_ignore_rules()
    svn_extension_rule()


test(body)
