from harness import *

svn_store = fixture / "store"
svn = fixture / "working copy"
git = fixture / "git"
NEW_BADGE = rgb(70, 167, 90)
ADDED_BADGE = rgb(51, 114, 181)
DELETED_BADGE = rgb(186, 65, 64)


def file_list_options():
    return saved_library().get("file_list", {})


def apply_option(id, applied):
    command(id)
    wait(lambda: applied() and "Ready" in status(), f"apply option {id}")


def svn_transitions():
    wait(lambda: row_color(ID.CHANGES, NEW_BADGE), "green new badge")
    assert chosen(0) == "Untracked   ·   a-new.txt" and enable(ID.PREPARE)
    command(ID.PREPARE)
    wait(lambda: label(ID.DIFF_LABEL).startswith("Versioned") and row_color(ID.CHANGES, ADDED_BADGE), "blue A after svn add")
    assert 'item="added"' in run("svn", "status", "--xml", "a-new.txt", cwd=svn)
    (svn / "z-delete.txt").unlink()
    command(ID.REFRESH)
    wait(lambda: count() == 2 and enable(ID.REFRESH), "detect missing file")
    assert "Missing" in chosen(1) and label(ID.PREPARE) == "Mark deleted"
    command(ID.PREPARE)
    wait(lambda: "Versioned" in label(ID.DIFF_LABEL) and "z-delete.txt" in label(ID.DIFF_LABEL) and enable(ID.REFRESH), "scheduled delete stays selected")
    assert 'item="deleted"' in run("svn", "status", "--xml", "z-delete.txt", cwd=svn)


def options_menu_stays_modeless():
    command(ID.FILE_LIST_MENU)
    window, handle, entries = menu_entries(wait(popup, "file list menu"))
    assert u.GetMenuState(handle, ID.VIEW_LIST, 0) & 8 and u.GetMenuState(handle, ID.SORT_PATH, 0) & 8
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty", "workspace switch with the menu open")
    dismiss_menu()
    choose(ID.WORKSPACE, 0)
    ready(svn.name)
    command(ID.FILE_LIST_MENU)
    click(menu_entries(wait(popup, "file list menu")), ID.SORT_DESCENDING)
    wait(lambda: file_list_options().get("descending") and row_color(ID.CHANGES, DELETED_BADGE), "descending chosen from the menu")
    assert paths() == ["z-delete.txt", "a-new.txt"]
    apply_option(ID.SHOW_IGNORED, lambda: count() == 3)
    assert "Ignored" in chosen(1) and not enable(ID.PREPARE) and not enable(ID.COMMIT)
    apply_option(ID.HIDE_UNTRACKED, lambda: file_list_options().get("hide_untracked"))
    assert count() == 3


def git_sorting_and_tree():
    choose(ID.REPOSITORIES, 1)
    ready(git.name)
    assert "new.png" not in paths() and "output.cache" in paths()
    apply_option(ID.SORT_DESCENDING, lambda: not file_list_options().get("descending"))
    apply_option(ID.HIDE_UNTRACKED, lambda: not file_list_options().get("hide_untracked"))
    apply_option(ID.SORT_FILENAME, lambda: file_list_options().get("sort") == "Filename")
    assert paths() == ["sub/alpha.txt", "bravo.rs", "sub/charlie.md", "new.png", "output.cache"], paths()
    assert "bravo.rs" in chosen(1)
    apply_option(ID.SORT_EXTENSION, lambda: file_list_options().get("sort") == "Extension")
    assert label(ID.DIFF_LABEL).endswith("bravo.rs")
    assert paths() == ["output.cache", "sub/charlie.md", "new.png", "bravo.rs", "sub/alpha.txt"], paths()
    apply_option(ID.SORT_STATUS, lambda: file_list_options().get("sort") == "Status")
    assert paths()[0] == "sub/charlie.md"
    apply_option(ID.VIEW_TREE, lambda: count() == 6)
    assert chosen(0) == "Diff" and not enable(ID.PREPARE), "a folder row must not stage its descendants"
    post(control(ID.CHANGES), 0x100, VK.LEFT, 1)
    wait(lambda: count() == 4, "collapse folder with Left")
    post(control(ID.CHANGES), 0x100, VK.RIGHT, 1)
    wait(lambda: count() == 6, "expand the same folder with Right")
    select(2)
    wait(lambda: label(ID.DIFF_LABEL).replace("\\", "/").endswith("sub/alpha.txt"), "tree row maps to alpha")
    command(ID.PREPARE)
    wait(lambda: count(ID.STAGED) == 2 and enable(ID.REFRESH), "staged row and its folder")
    assert run("git", "diff", "--cached", "--name-only", cwd=git) == "sub/alpha.txt"
    chosen(1, ID.STAGED)
    command(ID.UNSTAGE)
    wait(lambda: count(ID.STAGED) == 0 and enable(ID.REFRESH), "unstage the same path")
    assert run("git", "diff", "--cached", "--name-only", cwd=git) == ""
    apply_option(ID.HIDE_UNTRACKED, lambda: count() == 5)
    apply_option(ID.SHOW_IGNORED, lambda: count() == 4)
    close()
    start_at(git)
    wait(lambda: count() == 4, "tree preferences restored")
    assert file_list_options() == dict(tree=True, sort="Status", hide_untracked=True, show_ignored=False, descending=False, regex_filter=False), file_list_options()


def body():
    run("svnadmin", "create", str(svn_store))
    run("svn", "checkout", svn_store.as_uri(), str(svn))
    write(svn / "z-delete.txt", "tracked\n")
    run("svn", "add", "z-delete.txt", cwd=svn)
    run("svn", "propset", "svn:ignore", "*.cache", ".", cwd=svn)
    run("svn", "commit", "-qm", "fixture", cwd=svn)
    write(svn / "a-new.txt", "new\n")
    write(svn / "output.cache", "ignored\n")
    git_repository(git, {".gitignore": "*.cache\n", "sub/alpha.txt": "original\n", "bravo.rs": "original\n", "sub/charlie.md": "original\n"}, "base")
    write(git / "sub/alpha.txt", "changed\n")
    write(git / "bravo.rs", "changed\n")
    (git / "sub/charlie.md").unlink()
    write(git / "new.png", "new\n")
    write(git / "output.cache", "ignored\n")
    library.write_text(json.dumps({"workspaces": [
        {"name": "Tests", "repositories": [{"kind": "Svn", "root": str(svn)}, {"kind": "Git", "root": str(git)}]},
        {"name": "Empty"}]}), encoding="utf8")
    start_at(svn)
    svn_transitions()
    options_menu_stays_modeless()
    git_sorting_and_tree()


test(body)
