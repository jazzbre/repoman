from harness import *

alpha = fixture / "Alpha"
beta = fixture / "Beta"
LOCKED_WHILE_WRITING = ["REFRESH", "FETCH", "CHANGES", "PREPARE", "UNSTAGE", "DIFF", "MESSAGE", "COMMIT", "STAGED", "LOCAL_PAGE",
                        "HISTORY_PAGE_BUTTON", "REF_FILTER", "REFS", "DESCRIPTION", "SPLIT_OLD", "SPLIT_NEW", "DIFF_MODE",
                        "HISTORY_LIST", "TAB_COMMIT", "TAB_CHANGES", "TAB_TREE", "REVISION_FILES"]
GUARDED_COMMANDS = ["REFRESH", "FETCH", "PREPARE", "UNSTAGE", "COMMIT", "REMOVE_REPOSITORY", "MENU_REFRESH", "REPOSITORY_KEYS", "SELECT_ALL_CHANGES"]


def applied_keys(path):
    return saved_library().get("repository_ssh_keys", {}).get(str(beta)) == [str(path)]


def startup_scan_diff_and_save_overlap():
    hold("load")
    hold("scan-Alpha")
    launch(executable)
    entered("load")
    reported("Loading workspace settings")
    assert not enable(ID.WORKSPACE) and not enable(ID.ADD_REPO)
    assert class_name(control(ID.STATUS)) == "msctls_statusbar32"
    for width, height in [(950, 650), (1130, 780)]:
        u.SetWindowPos(main, None, 0, 0, width, height, 6)
        parent, bar = w.RECT(), w.RECT()

        def docked():
            u.GetClientRect(main, c.byref(parent))
            u.GetWindowRect(control(ID.STATUS), c.byref(bar))
            point = w.POINT(bar.left, bar.bottom)
            u.ScreenToClient(main, c.byref(point))
            return point.x == 0 and point.y == parent.bottom and bar.right - bar.left == parent.right
        wait(docked, "full-width status bar at the bottom after a resize")
        responsive()
    release("load")
    entered("scan-Alpha")
    reported("Refreshing Alpha")
    command(ID.DIFF_MODE)
    assert enable(ID.CHANGES) and enable(ID.DIFF) and enable(ID.MESSAGE) and not enable(ID.REFRESH)
    hold("save")
    choose(ID.REPOSITORIES, 1)
    entered("save")
    ready("Beta", 2)
    reported("Saving workspace settings", "Refreshing Alpha")
    set_text(control(ID.MESSAGE), "Preserved draft")
    release("scan-Alpha")
    hold("diff-Beta")
    hold("scan-Beta")
    command(ID.REFRESH)
    entered("scan-Beta")
    select(1)
    entered("diff-Beta")
    reported("Refreshing Beta", "Loading diff for Beta", "Saving workspace settings")
    assert enable(ID.CHANGES) and enable(ID.DIFF) and enable(ID.MESSAGE)
    assert not enable(ID.PREPARE) and not enable(ID.COMMIT)
    release("scan-Beta")
    ready("Beta", 2)
    assert enable(ID.PREPARE)
    select(0)
    release("diff-Beta")
    wait(lambda: "+Beta a.txt" in label(ID.DIFF), "the latest selected diff wins after a delayed read")
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty", "empty workspace navigation")
    reported("Saving workspace settings")
    choose(ID.WORKSPACE, 0)
    ready("Beta", 2)
    release("save")
    reported("Ready", "Beta")
    assert label(ID.MESSAGE) == "Preserved draft"


def key_validation_and_write_locks():
    identity = fixture / "identity.key"
    write_private_key_fixture(identity)
    hold("keys")
    edit(ID.REPOSITORY_KEYS, "Repository SSH keys", identity)
    entered("keys")
    reported("Checking SSH keys for Beta")
    assert not enable(ID.FETCH)
    choose(ID.REPOSITORIES, 0)
    ready("Alpha", 2)
    assert enable(ID.FETCH)
    responsive()
    release("keys")
    reported("Ready", "Alpha")
    wait(lambda: applied_keys(identity), "SSH keys saved for the original repository")
    choose(ID.REPOSITORIES, 1)
    ready("Beta", 2)
    missing = fixture / "does not exist.key"
    edit(ID.REPOSITORY_KEYS, "Repository SSH keys", missing)
    correction = dialog("Repository SSH keys")
    wait(lambda: "existing SSH key" in text(child(correction, 303)), "invalid key feedback")
    assert text(child(correction, 301)) == str(missing)
    choose(ID.REPOSITORIES, 0)
    ready("Alpha", 2)
    assert applied_keys(identity)
    set_text(child(correction, 301), str(identity))
    post(correction, 0x111, IDOK, 0)
    wait(lambda: menu_enabled(ID.GLOBAL_KEYS), "correction accepted")

    hold("write-Beta")
    choose(ID.REPOSITORIES, 1)
    ready("Beta", 2)
    command(ID.PREPARE)
    entered("write-Beta")
    reported("Staging", "Beta")
    assert not any(enable(getattr(ID, name)) for name in LOCKED_WHILE_WRITING), [name for name in LOCKED_WHILE_WRITING if enable(getattr(ID, name))]
    for name in GUARDED_COMMANDS:
        command(getattr(ID, name))
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty", "switch away from an exclusive operation")
    reported("Staging", "Beta")
    choose(ID.WORKSPACE, 0)
    wait(lambda: label(ID.TITLE) == "Beta" and not enable(ID.CHANGES), "return to the locked pane")
    release("write-Beta")
    ready("Beta", 2)
    wait(lambda: label(ID.COMMIT) == "Commit staged (1)", "only the selected path was staged")
    assert label(ID.MESSAGE) == "Preserved draft"
    set_text(control(ID.MESSAGE), "")


def failed_save_close_flush_and_corrupt_library():
    hold("fail-save")
    choose(ID.REPOSITORIES, 0)
    ready("Alpha", 2)
    reported("settings are unsaved")
    assert menu_enabled(ID.SAVE_SETTINGS_AGAIN) and not menu_enabled(ID.RECOVER_SETTINGS)
    release("fail-save")
    command(ID.SAVE_SETTINGS_AGAIN)
    reported("Ready", "Alpha")
    wait(lambda: saved_session()["active_repositories"]["Development"] == str(alpha), "latest settings recovered")
    hold("save")
    choose(ID.REPOSITORIES, 1)
    entered("save")
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty", "last navigation before close")
    post(main, 0x10, 0, 0)
    reported("before closing", "Saving workspace settings")
    responsive()
    release("save")
    app_process().wait(timeout=5)
    assert saved_session()["active_workspace"] == "Empty"
    assert saved_session()["active_repositories"]["Development"] == str(beta)
    persisted = library.read_text(encoding="utf-8")
    library.write_text("{", encoding="utf-8")
    launch(executable)
    reported("Could not load workspace settings")
    answer(wait(lambda: next((hwnd for hwnd, caption in windows() if caption == "repoman" and hwnd != main.handle and child(hwnd, IDYES)), None), "restore prompt"), IDNO)
    assert not enable(ID.ADD_REPO) and menu_enabled(ID.RECOVER_SETTINGS)
    assert library.read_text() == "{"
    library.write_text(persisted, encoding="utf-8")
    command(ID.RECOVER_SETTINGS)
    reported("Add a repository to get started")
    assert label(ID.TITLE) == "Empty" and enable(ID.ADD_REPO)


executable = None


def body():
    global executable
    executable = gated_build()
    for repository in (alpha, beta):
        git_repository(repository, {"a.txt": "Original a.txt\n", "b.txt": "Original b.txt\n"}, "Initial")
        for path in ["a.txt", "b.txt"]:
            write(repository / path, f"{repository.name} {path}\n")
    library.write_text(json.dumps({"workspaces": [{"name": "Development", "repositories": [{"root": str(repository), "kind": "Git"} for repository in [alpha, beta]]},
                                                  {"name": "Empty"}]}), encoding="utf-8")
    session.write_text(json.dumps({"active_workspace": "Development", "active_repositories": {"Development": str(alpha)}}), encoding="utf-8")
    startup_scan_diff_and_save_overlap()
    key_validation_and_write_locks()
    failed_save_close_flush_and_corrupt_library()


test(body)
