from harness import *

REMOTE, BRANCH = ID.FIRST_FIELD_ID, ID.FIRST_FIELD_ID + 1
NAME, CHECKOUT, AUTOSTASH = ID.FIRST_FIELD_ID, ID.FIRST_FIELD_ID + 1, ID.FIRST_FIELD_ID + 2


class ComboInfo(c.Structure):
    _fields_ = [("size", w.DWORD), ("item", w.RECT), ("button", w.RECT), ("state", w.DWORD), ("combo", w.HWND), ("edit", w.HWND), ("list", w.HWND)]


def pull_form_follows_the_remote():
    box = open_dialog(ID.PULL, "Pull")
    remotes, remote = combo_items(box, REMOTE)
    branches, branch = combo_items(box, BRANCH)
    assert remotes == ["origin", "upstream"] and remote == 0, remotes
    assert branches == ["origin/main", "origin/side"] and branch == 0, branches
    choose_combo(box, REMOTE, 1)
    wait(lambda: combo_items(box, BRANCH)[0] == ["upstream/extra", "upstream/main"], "branches follow remote")
    branches, branch = combo_items(box, BRANCH)
    assert branches[branch] == "upstream/main", "kept the same branch name"

    info = ComboInfo()
    info.size = c.sizeof(info)
    u.GetComboBoxInfo(child(box, BRANCH), c.byref(info))
    post(child(box, BRANCH), 0x14F, 1, 0)
    wait(lambda: u.IsWindowVisible(info.list), "dropdown open")
    time.sleep(0.5)
    shot(info.list, "form-dropdown-list.png")
    post(child(box, BRANCH), 0x14F, 0, 0)
    answer(box, IDCANCEL)


def pull_form_remembers_rebase():
    box = open_dialog(ID.PULL, "Pull")
    assert checked(box, ID.FIRST_FIELD_ID + 3), "rebase is ticked on a fresh profile"
    set_checked(box, ID.FIRST_FIELD_ID + 3, False)
    answer(box)
    wait(lambda: saved_library().get("pull") == {"rebase": False, "autostash": False}, "saved unticked")
    box = open_dialog(ID.PULL, "Pull")
    assert not checked(box, ID.FIRST_FIELD_ID + 3)
    answer(box, IDCANCEL)


def new_branch_form_validates_and_trims():
    box = open_dialog(ID.NEW_BRANCH, "New branch")
    post(box, 0x111, IDOK, 0)
    confirm("RepoMan", IDCANCEL)
    assert u.IsWindow(box), "empty name keeps the dialog open"
    set_checked(box, CHECKOUT, False)
    wait(lambda: not u.IsWindowEnabled(child(box, AUTOSTASH)), "stash disabled without checkout")
    set_text(child(box, NAME), "  spaced  ")
    answer(box)
    wait(lambda: "spaced" in g("branch", "--list", "spaced"), "created trimmed name")
    assert g("branch", "--show-current") == "main"


def rename_form_starts_with_the_name():
    click(branch_menu("spaced"), MENU.Rename)
    box = dialog("Rename branch")
    assert text(child(box, NAME)) == "spaced", text(child(box, NAME))
    set_text(child(box, NAME), "renamed")
    answer(box)
    wait(lambda: "renamed" in g("branch", "--list", "renamed"), "renamed")


def screenshots_in_both_schemes():
    for scheme in ["Dark", "Light"]:
        settings = saved_library()
        settings["appearance"] = {"scheme": scheme}
        library.write_text(json.dumps(settings), encoding="utf8")
        start_at(git)
        settled()
        for button, caption in [(ID.PULL, "Pull"), (ID.NEW_BRANCH, "New branch")]:
            box = open_dialog(button, caption)
            time.sleep(0.4)
            shot(box, f"form-{caption.replace(' ', '-').lower()}-{scheme.lower()}.png")
            answer(box, IDCANCEL)
        click(branch_menu("topic"), MENU.Merge)
        box = dialog("Merge")
        time.sleep(1)
        shot(box, f"form-merge-{scheme.lower()}.png")
        answer(box, IDCANCEL)
        close()


def body():
    for name in ["origin.git", "upstream.git"]:
        run("git", "init", "-q", "--bare", str(fixture / name))
    git_repository(git, {"a.txt": "1\n"})
    g("remote", "add", "origin", str(fixture / "origin.git"))
    g("remote", "add", "upstream", str(fixture / "upstream.git"))
    g("push", "-qu", "origin", "main")
    g("push", "-q", "origin", "main:side")
    g("push", "-q", "upstream", "main", "main:extra")
    g("branch", "topic")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()
    pull_form_follows_the_remote()
    pull_form_remembers_rebase()
    new_branch_form_validates_and_trims()
    rename_form_starts_with_the_name()
    close()
    screenshots_in_both_schemes()


test(body)
