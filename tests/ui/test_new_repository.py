from harness import *


def tabs():
    return send(control(ID.REPOSITORIES), 0x18B, 0, 0)


def open_folder(folder):
    edit(ID.OPEN_REPOSITORY, "Add local repository", folder)


def body():
    existing = git_repository(fixture / "Existing", {"file.txt": "one\n"})
    plain = fixture / "Plain folder"
    write(plain / "notes.txt", "notes\n")
    bare = fixture / "bare.git"
    run("git", "init", "-q", "--bare", str(bare))
    workspaces(("W", [existing]))
    env["GIT_CEILING_DIRECTORIES"] = str(fixture)
    start_at(existing)
    settled()

    open_folder(plain)
    box = wait(prompt_box, "offer to create a repository")
    question = " ".join(title(hwnd) for hwnd in descendants(box))
    assert str(plain) in question and "git init" in question, question
    wait(lambda: send(child(box, IDNO), 0xF2, 0, 0) & 8, "No focused by default")
    answer(box, IDNO)
    wait(lambda: menu_enabled(ID.OPEN_REPOSITORY), "finished opening")
    assert tabs() == 1 and not (plain / ".git").exists() and "Could not open" not in status(), status()

    open_folder(bare)
    wait(lambda: "Could not open" in status() and "bare Git repository" in status(), "a bare repository is explained")
    assert prompt_box() is None and not (bare / ".git").exists()

    open_folder(plain)
    answer(wait(prompt_box, "offer to create a repository again"), IDYES)
    ready(plain.name, 1)
    assert tabs() == 2 and (plain / ".git").is_dir()
    run("git", "config", "user.name", "Test", cwd=plain)
    run("git", "config", "user.email", "test@example.invalid", cwd=plain)
    command(ID.REFLOG_PAGE)
    wait(lambda: visible(ID.HISTORY_LIST), "reflog shown")
    settled()
    assert count(ID.HISTORY_LIST) == 0 and "fatal" not in status(), status()
    command(ID.LOCAL_PAGE)
    wait(lambda: visible(ID.CHANGES), "local changes shown")
    command(ID.STAGE_ALL)
    wait(lambda: run("git", "diff", "--cached", "--name-only", cwd=plain) == "notes.txt", "file staged")
    settled()
    assert not enable(ID.STASH) and not enable(ID.AMEND) and not menu_enabled(ID.RESET_ALL_CHANGES), "nothing to go back to without a commit"
    set_text(control(ID.MESSAGE), "First commit")
    press(ID.COMMIT)
    ready(plain.name, 0)
    assert run("git", "log", "--format=%s", cwd=plain) == "First commit"
    wait(lambda: enable(ID.AMEND), "Amend available after the first commit")


test(body)
