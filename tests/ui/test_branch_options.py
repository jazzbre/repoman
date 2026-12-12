from harness import *

NAME, CHECKOUT, AUTOSTASH = ID.FIRST_FIELD_ID, ID.FIRST_FIELD_ID + 1, ID.FIRST_FIELD_ID + 2


def create(name, checkout=None):
    box = open_dialog(ID.NEW_BRANCH, "New branch")
    if checkout is not None:
        set_checked(box, CHECKOUT, checkout)
    set_text(child(box, NAME), name)
    answer(box)


def body():
    git_repository(git, {"a.txt": "1\n2\n3\n"}, "base")
    g("switch", "-qc", "other")
    git_commit(git, "other change", {"a.txt": "1\n2\nother 3\n"})
    g("switch", "-q", "main")
    write(git / "a.txt", "local 1\n2\n3\n")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()

    box = open_dialog(ID.NEW_BRANCH, "New branch")
    assert checked(box, CHECKOUT) and not checked(box, AUTOSTASH)
    set_text(child(box, NAME), "feature/dx11_and_12")
    time.sleep(0.3)
    shot(box, "new-branch-dialog.png")
    shot(main, "new-branch-toolbar.png", [ID.ADD_REPO, ID.NEW_BRANCH])
    answer(box, IDCANCEL)
    create("feature/dx11_and_12")
    wait(lambda: g("branch", "--show-current") == "feature/dx11_and_12", "created and checked out")
    assert (git / "a.txt").read_text() == "local 1\n2\n3\n"

    create("feature")
    wait(lambda: "can't be created because the branch feature/dx11_and_12 exists" in status(), "prefix error")

    click(branch_menu("other"), MENU.Switch)
    confirm("RepoMan", IDYES)
    wait(lambda: g("branch", "--show-current") == "other", "switched after stash")
    settled()
    assert (git / "a.txt").read_text() == "local 1\n2\nother 3\n", (git / "a.txt").read_text()
    assert g("stash", "list") == ""

    create("plain", checkout=False)
    wait(lambda: "plain" in g("branch", "--list", "plain"), "plain created")
    assert g("branch", "--show-current") == "other"
    box = open_dialog(ID.NEW_BRANCH, "New branch")
    assert not checked(box, CHECKOUT) and not u.IsWindowEnabled(child(box, AUTOSTASH)), "remembered"
    set_checked(box, CHECKOUT, True)
    wait(lambda: u.IsWindowEnabled(child(box, AUTOSTASH)), "stash enabled with checkout")
    set_checked(box, AUTOSTASH, True)
    set_text(child(box, NAME), "stashed")
    write(git / "untracked.txt", "new\n")
    answer(box)
    wait(lambda: g("branch", "--show-current") == "stashed", "stashed branch")
    settled()
    assert g("stash", "list") == "", "untracked files are stashed and restored"
    assert (git / "untracked.txt").read_text() == "new\n"
    assert (git / "a.txt").read_text().replace("\r", "") == "local 1\n2\nother 3\n", (git / "a.txt").read_text()
    assert saved_library().get("branch", {}).get("autostash"), saved_library().get("branch")


test(body)
