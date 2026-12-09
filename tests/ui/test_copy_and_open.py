from harness import *


def body():
    git_repository(git, {"base.txt": "base"}, "base")
    write(git / "a.txt", "new")
    write(git / "b.txt", "new")
    workspaces(("Test", [git]))
    start_at(git)
    ready(git.name, 2)
    settled()
    command(ID.SELECT_ALL_CHANGES)
    wait(lambda: selected_count() == 2, "select all")
    click(menu_at(ID.CHANGES, True), MENU.CopyPath)
    wait(lambda: clipboard() == "a.txt\r\nb.txt", "relative paths of every selected file")
    click(menu_at(ID.CHANGES, True), MENU.CopyFullPath)
    wait(lambda: clipboard() == "\r\n".join(str(git / name) for name in ["a.txt", "b.txt"]), "full paths")
    click(branch_menu("main"), MENU.CopyBranch)
    wait(lambda: clipboard() == "main", "branch name")

    source = fixture / "probe.rs"
    write(source, '#![windows_subsystem="windows"]\nfn main(){std::fs::write(std::env::current_exe().unwrap().parent().unwrap().join(".git/opened-via-shell"),b"opened").unwrap();}\n')
    run("rustc", str(source), "-o", str(git / "probe.exe"))
    command(ID.LOCAL_PAGE)
    command(ID.REFRESH)
    wait(lambda: count() >= 3 and enable(ID.REFRESH), "probe listed")
    click(file_menu("probe.exe"), MENU.Open)
    wait(lambda: (git / ".git/opened-via-shell").exists(), "the shell Open command ran the file")


test(body)
