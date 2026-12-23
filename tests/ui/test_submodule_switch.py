from harness import *

env.update(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow", GIT_CONFIG_VALUE_0="always")
library, extra, colleague = fixture / "library", fixture / "extra source", fixture / "colleague"
module = git / "libs/lib"


def version():
    return read("rev-parse", "HEAD", cwd=module)


def switch(name, submodules):
    click(branch_menu(name), MENU.Switch)
    wait(lambda: f"Switched to {name}. {submodules}" in status(), f"{submodules} on {name}, {status()!r}")
    assert g("branch", "--show-current") == name
    settled()


def prepare():
    old = git_commit(git_repository(library), "old", {"version.txt": "old\n"})
    git_repository(extra, {"extra.txt": "extra\n"})
    git_repository(git, {"a.txt": "1\n"})
    g("submodule", "add", "-q", str(library), "libs/lib")
    g("commit", "-qm", "uses the old library")
    g("tag", "released")
    run("git", "clone", "-q", "--recurse-submodules", str(git), str(colleague))
    new = git_commit(library, "new", {"version.txt": "new\n"})
    run("git", "fetch", "-q", cwd=colleague / "libs/lib")
    run("git", "checkout", "-q", new, cwd=colleague / "libs/lib")
    git_commit(colleague, "uses the new library")
    run("git", "switch", "-q", "-c", "newer", cwd=colleague)
    run("git", "submodule", "add", "-q", str(extra), "extra", cwd=colleague)
    git_commit(colleague, "adds a submodule")
    g("remote", "add", "origin", str(colleague))
    g("fetch", "-q", "--no-recurse-submodules", "origin")
    g("branch", "-q", "--track", "newer", "origin/newer")
    g("branch", "-q", "--set-upstream-to=origin/main", "main")
    assert read("cat-file", "-t", new, cwd=module) == "", "the new library commit isn't downloaded yet"
    return old, new


def body():
    old, new = prepare()
    workspaces(("Tests", [git]))
    start_at(git)
    settled()

    switch("newer", "Updated extra, libs/lib.")
    assert version() == new and (git / "extra/extra.txt").exists()
    assert g("status", "--short") == ""
    wait(lambda: label(ID.LOCAL_PAGE) == "Local Changes (0)", "no submodule left behind as a change")
    shot(main, "submodules-switched.png")

    switch("main", "Updated libs/lib.")
    assert version() == old

    own = git_commit(module, "own work", {"own.txt": "mine\n"})
    switch("newer", "Didn't update libs/lib")
    assert version() == own and (module / "own.txt").exists()
    shot(main, "submodules-kept.png")

    run("git", "checkout", "-q", new, cwd=module)
    command(ID.REFRESH)
    settled()
    switch("main", "Updated libs/lib.")
    box = open_dialog(ID.PULL, "Pull")
    answer(box)
    wait(lambda: version() == new and "Updated libs/lib." in status(), "pull updates the submodule")
    settled()

    click(tag_menu("released"), MENU.TagCheckout)
    confirm(answer=IDYES)
    wait(lambda: version() == old and "Checked out tag released on a detached HEAD. Updated libs/lib." in status(), "tag checkout updates the submodule")


test(body)
