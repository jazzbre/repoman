from harness import *


def body():
    repository = git_repository(fixture / "Held", {"a.txt": "base\n"})
    write(repository / "a.txt", "changed\n")
    write(repository / "b.txt", "new\n")
    workspaces(("Tests", [repository]))
    gate_status()
    start_at(repository)
    ready("Held", 2)

    def staged():
        return run("git", "diff", "--cached", "--name-only", cwd=repository).split()

    def choose_during_refresh(command_id):
        settled()
        hold_status("Held")
        command(ID.REFRESH)
        status_entered("Held")
        click(menu_at(ID.LOCAL_PAGE), command_id)
        wait(lambda: "Starts when Held finishes refreshing" in status(), f"choice queued, {status()!r}")

    choose_during_refresh(MENU.StageAll)
    assert staged() == []
    menu = menu_at(ID.LOCAL_PAGE)
    assert u.GetMenuState(menu[1], MENU.ResetAllChanges, 0) & 3, "a second choice would replace the queued one"
    key(menu[0], VK.ESCAPE)
    wait(lambda: not popup(), "menu closed")
    release_status("Held")
    wait(lambda: staged() == ["a.txt", "b.txt"], "queued choice ran after the refresh")

    choose_during_refresh(MENU.UnstageAll)
    (fixture / "fail-Held").touch()
    release_status("Held")
    wait(lambda: "Cancelled the queued action" in status(), f"failed refresh cancels the choice, {status()!r}")
    assert staged() == ["a.txt", "b.txt"]


test(body)
