from harness import *

env.update(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow", GIT_CONFIG_VALUE_0="always")


def library_repository(name, commits):
    folder = git_repository(fixture / name)
    for number in range(commits):
        git_commit(folder, f"{name} change {number}", {"file.txt": f"{name} {number}\n"})
    return folder


def submodule_state(path):
    return g("submodule", "status", "--", path)[:1]


def body():
    lib = library_repository("lib", 2)
    tools_repository = library_repository("tools", 1)
    pinned = library_repository("pinned-source", 2)
    extra = library_repository("extra.git", 1)
    git_repository(git, {"a.txt": "1\n"})
    g("submodule", "add", "-q", str(lib), "libs/lib")
    g("submodule", "add", "-q", str(tools_repository), "tools")
    g("submodule", "add", "-q", str(pinned), "pinned")
    g("commit", "-qm", "submodules")
    g("submodule", "deinit", "-q", "-f", "tools")
    g("checkout", "-q", "HEAD~1", cwd=git / "pinned")
    write(git / "libs/lib/file.txt", "local edit\n")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()
    wait(lambda: reference_rows() == 10, f"submodule rows ({reference_rows()})")
    shot(main, "submodules-references.png", [ID.REFS])

    focus_row(8)
    wait(lambda: "recorded" in status(), "submodule details in the status bar")
    assert "pinned" in label(ID.HISTORY_TITLE)

    menu = menu_at(ID.REFS)
    shot(popup(), "submodules-menu.png")
    click(menu, MENU.CopySubmodulePath)
    wait(lambda: clipboard() == "pinned", "path copied")

    focus_row(6)
    menu = menu_at(ID.REFS)
    assert set(labels(menu)) == {MENU.UpdateSubmodule, MENU.SyncSubmodule, MENU.AddSubmodule}
    click(menu, MENU.UpdateSubmodule)
    wait(lambda: (git / "tools/.git").exists() and not submodule_state("pinned").startswith("+"), "update all initialized tools and reset pinned")
    settled()
    shot(main, "submodules-after-update.png", [ID.REFS])

    focus_row(6)
    click(menu_at(ID.REFS), MENU.AddSubmodule)
    box = dialog("Add submodule")
    set_text(child(box, ID.FIRST_FIELD_ID), str(extra))
    wait(lambda: text(child(box, ID.FIRST_FIELD_ID + 1)) == "extra", "path suggested from the URL")
    time.sleep(0.3)
    shot(box, "submodules-add-form.png")
    post(box, 0x111, IDOK, 0)
    wait(lambda: not u.IsWindow(box), "add form closed")
    wait(lambda: (git / "extra/.git").exists() and "extra" in (git / ".gitmodules").read_text(), "submodule added")
    settled()
    wait(lambda: reference_rows() == 11, "new submodule listed")

    def remove(row, path):
        focus_row(row)
        menu = menu_at(ID.REFS)
        assert labels(menu)[MENU.RemoveSubmodule] == f"Remove {path}…", labels(menu)
        click(menu, MENU.RemoveSubmodule)
        confirm(answer=IDYES)

    write(git / "extra/untracked.txt", "keep me\n")
    remove(8, "extra")
    wait(lambda: "hasn't recorded" in status(), f"submodule with new files kept, {status()!r}")
    assert (git / "extra/untracked.txt").exists() and "extra" in (git / ".gitmodules").read_text()
    (git / "extra/untracked.txt").unlink()
    remove(8, "extra")
    wait(lambda: not (git / "extra").exists() and "extra" not in (git / ".gitmodules").read_text(), "uncommitted submodule removed")
    settled()
    wait(lambda: reference_rows() == 10, "removed submodule no longer listed")
    g("submodule", "add", "-q", "--force", str(extra), "extra")
    command(ID.REFRESH)
    settled()
    wait(lambda: reference_rows() == 11, "submodule listed again")

    git_commit(git / "libs/lib", "moved lib")
    command(ID.REFRESH)
    command(ID.LOCAL_PAGE)
    settled()
    for row in range(count()):
        select(row)
        time.sleep(0.5)
        if "libs/lib" in label(ID.DIFF_LABEL):
            time.sleep(1.5)
            shot(main, "submodules-diff.png")
            break
    assert "> moved lib" in g("diff", "--submodule=log", "--", "libs/lib")

    command(ID.HISTORY_PAGE_BUTTON)
    settled()
    key_on_row(7, VK.RIGHT)
    wait(lambda: reference_rows() == 12, "libs folder expanded")
    focus_row(8)
    wait(lambda: "libs/lib" in status(), "nested submodule selected")
    shot(main, "submodules-tree.png", [ID.REFS])

    g("commit", "-qam", "record submodules")
    command(ID.REFRESH)
    settled()
    remove(10, "pinned")
    wait(lambda: "D\tpinned" in g("diff", "--cached", "--name-status").splitlines(), "committed submodule removed and staged")
    assert not (git / "pinned").exists()
    settled()
    wait(lambda: reference_rows() == 11 and "pinned" not in label(ID.HISTORY_TITLE), "committed submodule no longer listed or browsed")

    double_click_row(9)
    wait(lambda: label(ID.TITLE) == "extra", "double-click opened the submodule as a tab")
    tabs = [Path(entry["root"]).name for entry in saved_library()["workspaces"][0]["repositories"]]
    assert tabs == ["Git project", "extra"], tabs


test(body)
