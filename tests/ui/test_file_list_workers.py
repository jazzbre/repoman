from harness import *

alpha = fixture / "Alpha"
beta = fixture / "Beta"


def body():
    executable = gated_build()
    for repository in (alpha, beta):
        git_repository(repository, {"a.txt": "Original a.txt\n", "b.txt": "Original b.txt\n"}, "Initial")
        for path in ["a.txt", "b.txt"]:
            write(repository / path, f"{repository.name} {path}\n")
    library.write_text(json.dumps({"workspaces": [{"name": "Development", "repositories": [{"root": str(repository), "kind": "Git"} for repository in [alpha, beta]]},
                                                  {"name": "Empty"}]}), encoding="utf-8")
    session.write_text(json.dumps({"active_workspace": "Development", "active_repositories": {"Development": str(alpha)}}), encoding="utf-8")
    start_at(alpha, executable)
    ready("Alpha", 2)
    reported("Ready", "Alpha")

    hold("list")
    command(ID.SORT_FILENAME)
    entered("list")
    reported("Updating file list for Alpha")
    assert responsive() < 500 and not enable(ID.PREPARE)
    choose(ID.REPOSITORIES, 1)
    wait(lambda: label(ID.TITLE) == "Beta", "second repository navigable")
    reported("Updating file list for Alpha", "Refreshing Beta")
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty", "second workspace navigable")
    responsive()
    choose(ID.WORKSPACE, 0)
    wait(lambda: label(ID.TITLE) == "Beta", "workspace restored")
    choose(ID.REPOSITORIES, 0)
    wait(lambda: label(ID.TITLE) == "Alpha", "repository restored")
    write(alpha / "arrived-during-list.txt", "new while the list projection is held\n")
    command(ID.VIEW_TREE)
    command(ID.SORT_STATUS)
    responsive()
    release("list")
    ready("Alpha", 3)
    reported("Ready", "Alpha")
    options = saved_library()["file_list"]
    assert options["tree"] and options["sort"] == "Status", options

    hold("scan-Alpha")
    command(ID.REFRESH)
    entered("scan-Alpha")
    command(ID.FILE_LIST_MENU)
    menu = wait(popup, "file options shown during a scan")
    release("scan-Alpha")
    reported("Ready", "Alpha")
    assert popup() == menu, "the refresh finished while the menu stayed open"
    post(main, 0x1F, 0, 0)


test(body)
