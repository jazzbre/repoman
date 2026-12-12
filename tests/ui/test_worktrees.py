from harness import *

FIELD = ID.FIRST_FIELD_ID
BRANCH, CREATE, FOLDER = FIELD, FIELD + 1, FIELD + 2


def worktrees_header():
    return len(g("branch", "--format=%(refname:short)").splitlines()) + 4


def worktree_paths():
    return [line.split(" ", 1)[1].replace("/", "\\").lower() for line in g("worktree", "list", "--porcelain").splitlines() if line.startswith("worktree ")]


def reference_menu(row):
    command(ID.REFRESH)
    settled()
    set_text(control(ID.REF_FILTER), "")
    wait(lambda: reference_rows() > row, f"reference row {row}")
    focus_row(row)
    return menu_at(ID.REFS)


def new_worktree(branch, create=False, folder=None):
    menu = reference_menu(worktrees_header())
    assert {MENU.WorktreeAdd, MENU.WorktreePrune} <= set(menu[2]), menu[2]
    click(menu, MENU.WorktreeAdd)
    box = dialog("New worktree")
    set_text(child(box, BRANCH), branch)
    wait(lambda: text(child(box, FOLDER)) == f"../{branch}", "folder suggested from the branch")
    if folder:
        set_text(child(box, FOLDER), folder)
    set_checked(box, CREATE, create)
    answer(box)


def remove_worktree(force):
    click(reference_menu(worktrees_header() + 1), MENU.WorktreeRemove)
    box = dialog("Remove worktree")
    set_checked(box, FIELD, force)
    answer(box)


def body():
    git_repository(git, {"a.txt": "a\n"})
    g("branch", "topic")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)

    topic = fixture / "topic"
    new_worktree("topic")
    wait(lambda: (topic / "a.txt").is_file() and str(topic).lower() in worktree_paths(), "worktree created")
    command(ID.REFRESH)
    settled()
    shot(main, "worktrees.png", [ID.REFS])

    write(topic / "dirty.txt", "x\n")
    remove_worktree(False)
    wait(lambda: "failed" in status().lower() or "error" in status().lower() or "contains modified or untracked files" in status(), status())
    assert topic.is_dir()
    remove_worktree(True)
    wait(lambda: not topic.exists() and str(topic).lower() not in worktree_paths(), "worktree removed with force")

    stale = fixture / "stale"
    g("worktree", "add", "-q", str(stale), "-b", "stale")
    shutil.rmtree(stale)
    click(reference_menu(worktrees_header()), MENU.WorktreePrune)
    wait(lambda: str(stale).lower() not in worktree_paths(), "stale worktree pruned")

    new_worktree("fresh", create=True)
    wait(lambda: (fixture / "fresh" / "a.txt").is_file() and run("git", "rev-parse", "-q", "--verify", "refs/heads/fresh", cwd=git, check=False) != "", "worktree on a new branch")
    click(reference_menu(worktrees_header() + 1), MENU.WorktreeOpen)
    wait(lambda: label(ID.TITLE) == "fresh", "worktree opened as a tab")
    tabs = [Path(entry["root"]).name for entry in saved_library()["workspaces"][0]["repositories"]]
    assert tabs == [git.name, "fresh"], tabs


test(body)
