from harness import *

env.update(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow", GIT_CONFIG_VALUE_0="always")


def head(folder):
    return run("git", "rev-parse", "HEAD", cwd=folder)


def library_with_two_commits(name):
    folder = git_repository(fixture / name, {"file.txt": "1\n"})
    git_commit(folder, "second", {"file.txt": "2\n"})
    return folder


def question_box():
    return wait(lambda: next((hwnd for hwnd, name in windows() if name == "RepoMan" and hwnd != main.handle), None), "submodule question")


def discard(path):
    click(file_menu(path), MENU.Restore)
    confirm("Discard unstaged changes")


def body():
    git_repository(git, {"a.txt": "1\n"})
    g("submodule", "add", "-q", str(library_with_two_commits("moved-source")), "moved")
    g("submodule", "add", "-q", str(library_with_two_commits("dirty-source")), "dirty")
    g("commit", "-qm", "submodules")
    recorded_moved = head(git / "moved")
    recorded_dirty = head(git / "dirty")
    g("checkout", "-q", "HEAD~1", cwd=git / "moved")
    g("checkout", "-q", "HEAD~1", cwd=git / "dirty")
    write(git / "dirty/file.txt", "local\n")
    write(git / "dirty/scratch/notes.txt", "untracked\n")
    write(git / "a.txt", "changed\n")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()

    discard("moved")
    wait(lambda: head(git / "moved") == recorded_moved, "submodule without inner changes reset without a second question")
    assert (git / "a.txt").read_text() == "changed\n"

    discard("dirty")
    box = question_box()
    question = text(child(box, 0xFFFF))
    assert "dirty: 1 modified, 1 untracked" in question, question
    shot(box, "submodule-discard-question.png")
    answer(box, IDNO)
    settled()
    assert head(git / "dirty") != recorded_dirty
    assert (git / "dirty/scratch/notes.txt").exists()

    discard("dirty")
    answer(question_box(), IDYES)
    wait(lambda: head(git / "dirty") == recorded_dirty, "dirty submodule reset to the recorded commit")
    settled()
    assert not (git / "dirty/scratch").exists()
    assert (git / "dirty/file.txt").read_text() == "2\n"
    assert run("git", "status", "--porcelain", cwd=git / "dirty") == ""
    assert (git / "a.txt").read_text() == "changed\n"
    wait(lambda: "submodules" in notice(), f"reset reported ({notice()})")


test(body)
