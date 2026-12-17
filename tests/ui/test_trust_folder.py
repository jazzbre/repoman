from harness import *

global_config = fixture / "global.gitconfig"
repository = fixture / "Existing"


def prompt_box():
    return next((hwnd for hwnd, caption in windows() if caption == "RepoMan" and hwnd != main.handle), None)


def body():
    global_config.write_text("", encoding="utf-8")
    env["GIT_CONFIG_GLOBAL"] = str(global_config)
    git_repository(repository, {"file.txt": "original"})
    git_repository(git, {"nested/file.txt": "new"})
    env["GIT_TEST_ASSUME_DIFFERENT_OWNER"] = "1"
    workspaces(("W", [repository]), ("Other", []))
    session.write_text(json.dumps({"active_workspace": "W", "active_repositories": {"W": str(repository)}}), encoding="utf8")
    launch()
    box = wait(prompt_box, "trust prompt")
    question = " ".join(title(hwnd) for hwnd in descendants(box))
    assert repository.as_posix() in question and "safe.directory" in question, question
    yes, no = child(box, IDYES), child(box, IDNO)
    wait(lambda: send(no, 0xF2, 0, 0) & 8, "No focused by default")
    key(no, 0x25)
    wait(lambda: send(yes, 0xF2, 0, 0) & 8, "Left selects Yes")
    key(yes, VK.ESCAPE)
    wait(lambda: "Could not refresh" in status(), "error kept after No")
    time.sleep(2)
    assert prompt_box() is None, "asked again without a manual refresh"
    assert global_config.read_text(encoding="utf-8") == "", "No left the global config untouched"

    wait(lambda: enable(ID.REFRESH), "Refresh enabled")
    command(ID.REFRESH)
    answer(wait(prompt_box, "trust prompt after Refresh"), IDYES)
    wait(lambda: "[safe]\n\tdirectory = " + repository.as_posix() in global_config.read_text(encoding="utf-8"), "safe.directory written")
    wait(lambda: "Could not refresh" not in status() and label(ID.LOCAL_PAGE).startswith("Local Changes ("), "repository refreshed", 30)

    settled()
    for response in [IDNO, IDYES]:
        edit(ID.OPEN_REPOSITORY, "Add local repository", git / "nested")
        box = wait(prompt_box, "trust prompt during initial discovery")
        question = " ".join(title(hwnd) for hwnd in descendants(box))
        assert git.as_posix() in question and "nested" not in question, question
        if response == IDYES:
            choose(ID.WORKSPACE, 1)
            wait(lambda: label(ID.TITLE) == "Other", "switch while trust prompt is open")
        answer(box, response)
        wait(lambda: menu_enabled(ID.OPEN_REPOSITORY), "finished opening")
        if response == IDNO:
            assert git.as_posix() not in global_config.read_text(encoding="utf-8")
            assert send(control(ID.REPOSITORIES), 0x18B, 0, 0) == 1
    assert label(ID.TITLE) == "Other"
    assert send(control(ID.REPOSITORIES), 0x18B, 0, 0) == 0
    choose(ID.WORKSPACE, 0)
    ready(git.name, 0)
    assert global_config.read_text(encoding="utf-8").count(git.as_posix()) == 1


test(body)
