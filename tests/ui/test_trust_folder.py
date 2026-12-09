from harness import *

global_config = fixture / "global.gitconfig"
repository = ROOT


def prompt_box():
    return next((hwnd for hwnd, caption in windows() if caption == "RepoMan" and hwnd != main.handle), None)


def body():
    global_config.write_text("", encoding="utf-8")
    env["GIT_CONFIG_GLOBAL"] = str(global_config)
    probe = subprocess.run(["git", "status", "--porcelain"], cwd=repository, env=env, capture_output=True, text=True)
    if "dubious ownership" not in probe.stderr:
        raise Skip("the repository folder belongs to the current user, so Git never asks to trust it")
    library.write_text(json.dumps({"workspaces": [{"name": "W", "repositories": [{"kind": "Git", "root": str(repository)}]}]}), encoding="utf8")
    session.write_text(json.dumps({"active_workspace": "W", "active_repositories": {"W": str(repository)}}), encoding="utf8")
    launch()
    box = wait(prompt_box, "trust prompt")
    question = " ".join(title(hwnd) for hwnd in descendants(box))
    assert repository.as_posix() in question and "safe.directory" in question, question
    answer(box, IDNO)
    wait(lambda: "Could not refresh" in status(), "error kept after No")
    time.sleep(2)
    assert prompt_box() is None, "asked again without a manual refresh"
    assert global_config.read_text(encoding="utf-8") == "", "No left the global config untouched"

    wait(lambda: enable(ID.REFRESH), "Refresh enabled")
    command(ID.REFRESH)
    answer(wait(prompt_box, "trust prompt after Refresh"), IDYES)
    wait(lambda: "[safe]\n\tdirectory = " + repository.as_posix() in global_config.read_text(encoding="utf-8"), "safe.directory written")
    wait(lambda: "Could not refresh" not in status() and label(ID.LOCAL_PAGE).startswith("Local Changes ("), "repository refreshed", 30)


test(body)
