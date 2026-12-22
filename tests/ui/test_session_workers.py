from harness import *

alpha = fixture / "Alpha"
beta = fixture / "Beta"


def place(x, y, width, height):
    assert u.SetWindowPos(main, None, x, y, width, height, 0x14)
    rect = w.RECT()
    u.GetWindowRect(main, c.byref(rect))
    return dict(left=rect.left, top=rect.top, width=rect.right - rect.left, height=rect.bottom - rect.top, maximized=False)


def body():
    executable = gated_build()
    for repository in (alpha, beta):
        git_repository(repository, {"a.txt": "Original a.txt\n", "b.txt": "Original b.txt\n"}, "Initial")
        for path in ["a.txt", "b.txt"]:
            write(repository / path, f"{repository.name} {path}\n")
    library.write_text(json.dumps({"workspaces": [{"name": "Development", "repositories": [{"root": str(repository), "kind": "Git"} for repository in [alpha, beta]]},
                                                  {"name": "Empty"}]}), encoding="utf-8")
    session.write_text(json.dumps({"active_workspace": "Development", "active_repositories": {"Development": str(alpha)},
                                   "window": {"left": 1, "top": 2, "width": 940, "height": 620, "maximized": True}}), encoding="utf8")
    hold("load")
    launch(executable)
    entered("load")
    expected = place(41, 36, 1170, 720)
    responsive()
    hold("save")
    release("load")
    ready("Alpha", 2)
    entered("save")
    assert not u.IsZoomed(main), "a move during the delayed load wins over the saved maximized state"
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty", "switch workspace while a save is held")
    choose(ID.WORKSPACE, 0)
    ready("Alpha", 2)
    choose(ID.REPOSITORIES, 1)
    ready("Beta", 2)
    reported("Saving workspace settings")
    expected = place(47, 54, 1300, 790)
    post(main, 0x10, 0, 0)
    reported("before closing")
    responsive()
    release("save")
    app_process().wait(timeout=6)
    assert saved_session()["window"] == expected, (saved_session()["window"], expected)
    assert saved_session()["active_repositories"]["Development"] == str(beta)

    launch(executable)
    ready("Beta", 2)
    hold("fail-save")
    edit(ID.NEW_WORKSPACE, "New workspace", "Pending workspace")
    reported("settings are unsaved")
    choose(ID.WORKSPACE, 0)
    ready("Beta", 2)
    reported("settings are unsaved")
    release("fail-save")
    command(ID.SAVE_SETTINGS_AGAIN)
    reported("Ready", "Beta")
    assert "Pending workspace" in [entry["name"] for entry in saved_library()["workspaces"]]
    assert saved_session()["active_workspace"] == "Development"


test(body)
