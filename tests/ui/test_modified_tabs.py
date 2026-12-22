from harness import *

names = ["Active", "Edited", "Untracked", "A repository with a name too long for its tab", "Clean"]


def tab(index):
    image = capture(main.handle)
    return pixels_in(image, tab_area(image, index))


def tabs():
    time.sleep(0.6)
    return [tab(index) for index in range(len(names))]


def changed(before, after):
    return [names[index] for index in range(len(names)) if before[index] != after[index]]


def return_to_app():
    time.sleep(2.2)
    send(main, 0x1C, 1, 0)


def unopened_tabs_are_checked_in_the_background():
    reported("Ready", "Active", "Checking Edited for local changes")
    status_entered("Edited")
    responsive()
    waiting = tabs()
    release_status("Edited")
    wait(lambda: "Checking" not in status(), "every tab checked")
    marked = tabs()
    assert changed(waiting, marked) == ["Edited", "Untracked", names[3]], changed(waiting, marked)
    shot(main, "modified-tabs.png", [ID.REPOSITORIES])
    return waiting, marked


def hiding_untracked_files_hides_their_star(clean, marked):
    command(ID.HIDE_UNTRACKED)
    settled()
    assert changed(clean, tabs()) == ["Edited", names[3]]
    command(ID.HIDE_UNTRACKED)
    settled()
    assert changed(marked, tabs()) == []


def returning_to_the_app_updates_every_tab(repositories, clean, marked):
    write(repositories[1] / "a.txt", "one\n")
    write(repositories[4] / "a.txt", "edited\n")
    return_to_app()
    wait(lambda: tab(4) != marked[4] and tab(1) == clean[1], "the stars follow edits made outside repoman")
    write(repositories[4] / "a.txt", "one\n")
    return_to_app()
    wait(lambda: tab(4) == marked[4], "the star goes away with the last change")


def the_open_tab_follows_its_own_refresh(repositories, clean):
    settled()
    write(repositories[0] / "a.txt", "edited\n")
    command(ID.REFRESH)
    ready("Active", 1)
    wait(lambda: tab(0) != clean[0], "the open tab is marked")
    command(ID.STAGE_ALL)
    wait(lambda: label(ID.STAGED_LABEL) == "Staged (1)", "change staged")
    set_text(control(ID.MESSAGE), "Edited")
    press(ID.COMMIT)
    ready("Active", 0)
    wait(lambda: tab(0) == clean[0], "a commit removes the star")


def body():
    gate_status()
    repositories = [git_repository(fixture / name, {"a.txt": "one\n"}) for name in names]
    write(repositories[1] / "a.txt", "edited\n")
    write(repositories[2] / "new.txt", "new\n")
    write(repositories[3] / "a.txt", "edited\n")
    workspaces(("W", repositories))
    hold_status("Edited")
    start_at(repositories[0])
    clean, marked = unopened_tabs_are_checked_in_the_background()
    hiding_untracked_files_hides_their_star(clean, marked)
    returning_to_the_app_updates_every_tab(repositories, clean, marked)
    the_open_tab_follows_its_own_refresh(repositories, clean)


test(body)
