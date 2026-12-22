from harness import *

env.update(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow", GIT_CONFIG_VALUE_0="always")
URL, BRANCH = ID.FIRST_FIELD_ID, ID.FIRST_FIELD_ID + 1


def submodule_menu():
    command(ID.REFRESH)
    filter_references("libs/lib")
    time.sleep(0.5)
    for row in reversed(range(reference_rows())):
        focus_row(row)
        if "libs/lib" in status():
            return menu_at(ID.REFS)
    raise AssertionError("submodule not listed")


def submodule_source():
    source = git_repository(fixture / "source", {"file.txt": "one\n"}, branch="master")
    g("submodule", "add", "-q", "--name", "library", str(source), "libs/lib")
    g("commit", "-qm", "submodule")
    run("git", "switch", "-q", "-c", "main", cwd=source)
    git_commit(source, "newest on the new default branch", {"file.txt": "two\n"})
    run("git", "switch", "-q", "-c", "dev", cwd=source)
    git_commit(source, "newest on dev", {"file.txt": "three\n"})
    run("git", "switch", "-q", "main", cwd=source)
    return source


def submodules():
    source = submodule_source()
    module = git / "libs/lib"
    moved = fixture / "moved.git"
    run("git", "clone", "-q", "--bare", str(source), str(moved))
    commit_of = lambda branch: run("git", "rev-parse", branch, cwd=source)
    checked_out = lambda: read("rev-parse", "HEAD", cwd=module)
    setting = lambda name: read("config", "--file", ".gitmodules", f"submodule.library.{name}")

    menu = submodule_menu()
    names = labels(menu)
    assert (names[MENU.UpdateSubmoduleToLatest], names[MENU.EditSubmodule]) == ("Update to Latest Commit", "Edit URL and Branch…"), names
    shot(popup(), "edit-urls-submodule-menu.png")
    click(menu, MENU.UpdateSubmoduleToLatest)
    wait(lambda: checked_out() == commit_of("main"), f"latest commit of the renamed default branch, {status()!r}")
    wait(lambda: "Commit it to record" in status(), "new commit reported")

    click(submodule_menu(), MENU.EditSubmodule)
    box = dialog("Edit submodule")
    assert (text(child(box, URL)), text(child(box, BRANCH))) == (str(source), ""), text(child(box, URL))
    set_text(child(box, URL), str(moved))
    set_text(child(box, BRANCH), "dev")
    time.sleep(0.3)
    shot(box, "edit-urls-submodule.png")
    answer(box)
    wait(lambda: (setting("url"), setting("branch")) == (str(moved), "dev"), "URL and branch saved")
    wait(lambda: read("remote", "get-url", "origin", cwd=module) == str(moved), "checkout points to the new URL")
    assert (git / ".gitmodules").read_text().count("[submodule") == 1
    assert checked_out() == commit_of("main"), "saving doesn't move the submodule"
    wait(lambda: ".gitmodules" in read("status", "--short"), "change left to commit")

    menu = submodule_menu()
    assert labels(menu)[MENU.UpdateSubmoduleToLatest] == "Update to Latest Commit of dev", labels(menu)
    click(menu, MENU.UpdateSubmoduleToLatest)
    wait(lambda: checked_out() == commit_of("dev"), f"latest commit of dev, {status()!r}")
    settled()
    g("commit", "-qam", "record")
    click(submodule_menu(), MENU.UpdateSubmoduleToLatest)
    wait(lambda: "already recorded" in status(), f"nothing newer reported, {status()!r}")

    click(submodule_menu(), MENU.OpenSubmodule)
    wait(lambda: label(ID.TITLE) == "lib", "submodule opened")
    ready("lib", 0)
    box = edit_url("Edit Remote URL…", "Edit remote URL")
    notes = [text(handle) for handle in descendants(box)]
    assert any("is a submodule of" in note and git.name in note for note in notes), notes
    shot(box, "edit-urls-inside-submodule.png")
    answer(box, IDCANCEL)


def body():
    git_repository(git, {"a.txt": "a\n"})
    g("config", "user.name", "Test")
    g("config", "user.email", "test@example.invalid")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)
    command(ID.HISTORY_PAGE_BUTTON)
    settled()
    submodules()


test(body)
