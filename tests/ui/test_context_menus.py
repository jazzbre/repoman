from harness import *

git = fixture / "git"
svn_store = fixture / "store"
svn = fixture / "working copy"
bare = fixture / "bare"
other = fixture / "other"
worktree = fixture / "topic-tree"
NAME, CHECKOUT = ID.FIRST_FIELD_ID, ID.FIRST_FIELD_ID + 1
PULL_AUTOSTASH = ID.FIRST_FIELD_ID + 4


def current_branch():
    return run("git", "branch", "--show-current", cwd=git, check=False)


def git_here(*args):
    return g(*args, cwd=git)


def svn_here(*args):
    return run("svn", *args, cwd=svn)


def reference_menu(name, wanted_command):
    filter_references(name)
    for row in range(1, reference_rows()):
        try:
            menu = branch_menu(name, row)
        except AssertionError:
            continue
        if wanted_command in menu[2]:
            return menu
        dismiss_menu()
    raise AssertionError(f"no row for {name} offers {wanted_command}")


def fill_form(caption, value, checkout=None):
    box = dialog(caption)
    set_text(child(box, NAME), value)
    if checkout is not None:
        set_checked(box, CHECKOUT, checkout)
    answer(box)


def pull_from_menu(name, pulled):
    click(branch_menu(name), MENU.Pull)
    box = dialog("Pull")
    set_checked(box, PULL_AUTOSTASH, True)
    post(main, 0x1C, 1, 0)
    time.sleep(1)
    answer(box)
    wait(pulled, "pull")


def upstream_commit(message, path):
    git_commit(other, message, {path: message + "\n"})
    run("git", "push", "-q", cwd=other)


def git_file_menus():
    chosen(2)
    menu = menu_at(ID.CHANGES, mouse=True)
    assert MENU.Ignore in menu[2] and MENU.Restore not in menu[2], menu[2]
    click(menu, MENU.Prepare)
    wait(lambda: "[only].tmp" in git_here("diff", "--cached", "--name-only") and enable(ID.REFRESH), "right-click stages the clicked row")
    click(file_menu("[only].tmp", ID.STAGED), MENU.Unstage)
    wait(lambda: "[only].tmp" not in git_here("diff", "--cached", "--name-only") and enable(ID.REFRESH), "unstage")

    command(ID.SELECT_ALL_CHANGES)
    wait(lambda: selected_count() == 3, "select all working paths")
    menu = menu_at(ID.CHANGES, mouse=True)
    assert MENU.Open not in menu[2] and MENU.CopyPath in menu[2] and MENU.Prepare in menu[2], menu[2]
    assert selected_count() == 3
    dismiss_menu()

    click(file_menu("[only].tmp"), MENU.Ignore)
    wait(lambda: (git / ".gitignore").is_file() and git_here("check-ignore", "[only].tmp") == "[only].tmp", "literal Git ignore")
    assert git_here("ls-files", "--others", "--exclude-standard", "--", "a.tmp") == ""

    click(file_menu("a.txt"), MENU.Restore)
    confirm("Discard unstaged changes", IDCANCEL)
    assert (git / "a.txt").read_text() == "unstaged\n"
    click(file_menu("a.txt"), MENU.Restore)
    box = dialog("Discard unstaged changes")
    assert text(child(box, 301)) == "a.txt"
    choose(ID.REPOSITORIES, 1)
    ready(svn.name)
    confirm("Discard unstaged changes")
    wait(lambda: (git / "a.txt").read_text() == "staged\n", "the confirmation acts on the repository it was opened for")
    assert (svn / "a@b.txt").read_text() == "changed\n"
    assert git_here("show", ":a.txt") == "staged"


def svn_file_menus():
    click(file_menu("a@b.txt"), MENU.History)
    wait(lambda: count(ID.HISTORY_LIST) == 1 and "File history" in label(ID.SIDEBAR_TITLE), "SVN file history")
    command(ID.LOCAL_PAGE)
    click(file_menu("a@b.txt"), MENU.Restore)
    confirm("Revert changes")
    wait(lambda: (svn / "a@b.txt").read_text() == "base\n", "SVN revert")
    click(file_menu("[only].tmp"), MENU.Ignore)
    wait(lambda: "[[]only].tmp" in svn_here("proplist", "--verbose", "."), "SVN ignore")
    assert "ignored" in svn_here("status", "--xml", "--no-ignore", "[only].tmp")
    settled()
    write(svn / "foo.tmp", "add")
    command(ID.REFRESH)
    wait(lambda: enable(ID.REFRESH) and count() == 2, "SVN untracked file")
    click(file_menu("foo.tmp"), MENU.Prepare)
    wait(lambda: 'item="added"' in svn_here("status", "--xml", "foo.tmp"), "SVN add")
    settled()
    (svn / "other.txt").unlink()
    command(ID.REFRESH)
    wait(lambda: enable(ID.REFRESH) and count() == 3, "SVN missing file")
    click(file_menu("other.txt"), MENU.Prepare)
    wait(lambda: 'item="deleted"' in svn_here("status", "--xml", "other.txt"), "SVN mark deleted")
    choose(ID.REPOSITORIES, 0)
    ready(git.name)
    settled()
    click(file_menu("a.txt", ID.STAGED), MENU.History)
    wait(lambda: count(ID.HISTORY_LIST) == 1 and "File history" in label(ID.SIDEBAR_TITLE), "Git file history")
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) == 2, "whole repository history")


def branch_actions():
    click(branch_menu("topic"), MENU.Create)
    fill_form("New branch", "from-topic", checkout=False)
    wait(lambda: "from-topic" in git_here("branch", "--list", "from-topic"), "create branch")
    click(branch_menu("from-topic"), MENU.Rename)
    fill_form("Rename branch", "renamed")
    wait(lambda: "renamed" in git_here("branch", "--list", "renamed"), "rename")
    click(branch_menu("renamed"), MENU.Switch)
    wait(lambda: current_branch() == "renamed", "switch")
    assert MENU.Delete not in branch_menu("renamed")[2], "the current branch cannot be deleted"
    dismiss_menu()
    click(branch_menu("main"), MENU.Switch)
    wait(lambda: current_branch() == "main", "switch back")
    click(branch_menu("renamed"), MENU.Delete)
    confirm(answer=IDYES)
    wait(lambda: not git_here("branch", "--list", "renamed"), "safe delete")
    click(reference_menu("remoteonly", MENU.Track), MENU.Track)
    fill_form("Check out remote branch", "tracking-test")
    wait(lambda: current_branch() == "tracking-test", "track")
    assert git_here("rev-parse", "--abbrev-ref", "@{upstream}") == "origin/remoteonly"
    click(branch_menu("main"), MENU.Switch)
    wait(lambda: current_branch() == "main", "back on main")


def push_locks_only_its_repository():
    git_here("commit", "-qm", "staged work")
    hook = git / ".git/hooks/pre-push"
    write(hook, "#!/bin/sh\ntouch .git/push-entered\nwhile test -e .git/hold-push; do sleep .1; done\n")
    hold_push = git / ".git/hold-push"
    hold_push.touch()
    cleanups.append(lambda: hold_push.unlink(missing_ok=True))
    click(branch_menu("main"), MENU.Push)
    answer(dialog("Push"))
    wait(lambda: (git / ".git/push-entered").is_file(), "pre-push hook entered")
    assert not enable(ID.CHANGES) and not enable(ID.REFRESH) and enable(ID.WORKSPACE) and enable(ID.REPOSITORIES)
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty" and "Pushing branch" in status(), "progress shown in another workspace")
    choose(ID.WORKSPACE, 0)
    wait(lambda: label(ID.TITLE) == git.name and not enable(ID.CHANGES), "still locked")
    choose(ID.REPOSITORIES, 1)
    ready(svn.name)
    assert enable(ID.CHANGES) and "Pushing branch" in status()
    hold_push.unlink()
    wait(lambda: run("git", "rev-parse", "refs/heads/main", cwd=bare) == git_here("rev-parse", "main"), "pushed to the upstream")
    choose(ID.REPOSITORIES, 0)
    ready(git.name)
    settled()


def pull_merge_and_refusals():
    run("git", "clone", "-q", "-b", "main", str(bare), str(other))
    upstream_commit("upstream", "incoming.txt")
    pull_from_menu("main", lambda: (git / "incoming.txt").is_file())
    settled()
    git_here("branch", "-f", "topic", "main")
    git_here("worktree", "add", "-q", str(worktree), "topic")
    git_commit(worktree, "topic update", {"merged.txt": "merge\n"})
    command(ID.REFRESH)
    settled()
    click(branch_menu("topic"), MENU.Merge)
    answer(dialog("Merge"))
    wait(lambda: (git / "merged.txt").is_file(), "merge")
    settled()
    git_commit(worktree, "unmerged", {"unmerged.txt": "new\n"})
    git_here("branch", "not-merged", "topic")
    command(ID.REFRESH)
    settled()
    click(branch_menu("not-merged"), MENU.Delete)
    confirm(answer=IDYES)
    wait(lambda: "not fully merged" in status(), "safe deletion refusal")
    assert git_here("branch", "--list", "not-merged")
    upstream_commit("upstream again", "diverged.txt")
    pull_from_menu("main", lambda: (git / "diverged.txt").is_file() and enable(ID.REFRESH))
    assert git_here("rev-list", "--count", "HEAD..origin/main") == "0"
    assert git_here("rev-list", "--merges", "origin/main..HEAD") == ""


def body():
    git_repository(git, {"a.txt": "committed\n"}, "first file")
    git_commit(git, "unrelated commit", {"b.txt": "other\n"})
    git_here("branch", "topic")
    run("git", "init", "-q", "--bare", str(bare))
    git_here("remote", "add", "origin", str(bare))
    git_here("push", "-qu", "origin", "main")
    git_here("push", "-q", "origin", "topic:refs/heads/remoteonly")
    write(git / "a.txt", "staged\n")
    git_here("add", "a.txt")
    write(git / "a.txt", "unstaged\n")
    write(git / "b.txt", "working\n")
    write(git / "[only].tmp", "ignore\n")
    run("svnadmin", "create", str(svn_store))
    run("svn", "checkout", svn_store.as_uri(), str(svn))
    write(svn / "a@b.txt", "base\n")
    svn_here("add", "a@b.txt@")
    svn_here("commit", "-qm", "initial svn")
    write(svn / "other.txt", "another\n")
    svn_here("add", "other.txt")
    svn_here("commit", "-qm", "unrelated svn")
    write(svn / "a@b.txt", "changed\n")
    write(svn / "[only].tmp", "ignore\n")
    library.write_text(json.dumps({"workspaces": [
        {"name": "Tests", "repositories": [{"kind": "Git", "root": str(git)}, {"kind": "Svn", "root": str(svn)}]},
        {"name": "Empty"}]}), encoding="utf8")
    start_at(git)
    settled()
    git_file_menus()
    svn_file_menus()
    branch_actions()
    push_locks_only_its_repository()
    pull_merge_and_refusals()


test(body)
