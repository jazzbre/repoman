from harness import *

git = fixture / "Git project"
svn = fixture / "SVN café"
svn_store = fixture / "store"
tracked = git / "mix [é] @.txt"
global_key = fixture / ".ssh" / "global 'key"
workspace_key = fixture / "workspace $key"
repository_key = fixture / "repository key"
BUSY_CONTROLS = (ID.REFRESH, ID.FETCH, ID.PREPARE, ID.UNSTAGE, ID.COMMIT)
BROWSING_CONTROLS = (ID.CHANGES, ID.DIFF, ID.MESSAGE)
BUSY_MENUS = (ID.REMOVE_REPOSITORY, ID.MENU_REFRESH, ID.REPOSITORY_KEYS)


def ssh_lines():
    return (fixture / "ssh.log").read_text().splitlines()


def message(value):
    set_text(control(ID.MESSAGE), value)


def git_commit_stage_and_retry():
    edit(ID.NEW_WORKSPACE, "New workspace", "Development")
    edit(ID.OPEN_REPOSITORY, "Add local repository", git)
    ready(git.name, 3)
    if not visible(ID.DIFF):
        command(ID.DIFF_MODE)
    wait(lambda: visible(ID.DIFF), "unified diff view")
    selection_with("Staged", ID.STAGED)
    wait(lambda: "+staged contents" in diff_text(), "staged diff")
    message("Selected index version")
    wait(lambda: enable(ID.COMMIT), "commit staged enabled")
    g("config", "user.name", "", cwd=git)
    command(ID.COMMIT)
    wait(lambda: "failed in" in status() and enable(ID.REFRESH), "failed commit in the status bar")
    assert len([1 for _, caption in windows() if caption == "repoman"]) == 1
    command(ID.STATUS)
    details = dialog("Activity")
    assert enable(ID.CHANGES) and u.IsWindowEnabled(main)
    post(details, 0x10, 0, 0)
    wait(lambda: not u.IsWindow(details), "activity closed")
    wait(lambda: enable(ID.REFRESH) and enable(ID.COMMIT), "commit can be retried")
    assert label(ID.MESSAGE) == "Selected index version"
    assert g("show", "HEAD:" + tracked.name, cwd=git) == "first"
    g("config", "user.name", "Workspace Test", cwd=git)
    command(ID.COMMIT)
    ready(git.name, 2)
    assert g("show", "HEAD:" + tracked.name, cwd=git) == "staged contents"
    assert tracked.read_text() == "unstaged contents\n"
    selection_with("Untracked")
    wait(lambda: "+new file" in diff_text(), "untracked preview")
    command(ID.PREPARE)
    wait(lambda: label(ID.COMMIT) == "Commit staged (1)" and enable(ID.REFRESH), "stage new file")
    selection_with("Staged", ID.STAGED)
    command(ID.UNSTAGE)
    wait(lambda: label(ID.COMMIT) == "Commit staged (0)" and enable(ID.REFRESH), "unstage new file")


def keys_by_scope():
    def global_key_acl():
        acl = fixture / "key-acl.txt"
        run("icacls", str(global_key), "/save", str(acl))
        return acl.read_text(encoding="utf-16-le")

    run("attrib", "+H", str(global_key.parent))
    run("attrib", "+H", str(global_key))
    original_acl = global_key_acl()
    assert ";;;WD)" in original_acl
    command(ID.GLOBAL_KEYS)
    editor = dialog("Global SSH keys")
    post(editor, 0x111, 302, 0)
    file_dialog("Choose a private key", global_key)
    wait(lambda: text(child(editor, 301)) == str(global_key), "selected hidden SSH key")
    answer(editor)
    permissions = dialog("SSH key permissions")
    assert str(global_key) in text(child(permissions, 400))
    assert text(child(permissions, IDOK)) == "Fix Permissions"
    answer(permissions, IDCANCEL)
    editor = dialog("Global SSH keys")
    assert text(child(editor, 301)) == str(global_key)
    assert global_key_acl() == original_acl, "Cancel changed the key permissions"
    answer(editor)
    answer(dialog("SSH key permissions"))
    wait(lambda: saved_library().get("ssh_keys") == [str(global_key)], "fixed key saved")
    assert ";;;WD)" not in global_key_acl()
    edit(ID.WORKSPACE_KEYS, "Workspace SSH keys", workspace_key)
    edit(ID.REPOSITORY_KEYS, "Repository SSH keys", f"{repository_key}\r\n{global_key}")
    wait(lambda: enable(ID.FETCH), "repository keys applied")
    command(ID.FETCH)
    wait(lambda: "Fetch complete" in status(), "Git fetch over SSH")
    line = ssh_lines()[-1]
    assert line.index(repository_key.as_posix()) < line.index(global_key.as_posix()), line
    assert workspace_key.as_posix() not in line and "IdentitiesOnly=yes" in line, line


def svn_commits_over_ssh():
    message("Draft for Git")
    edit(ID.OPEN_REPOSITORY, "Add local repository", svn)
    ready(svn.name, 2)
    wait(lambda: "+first selected diff" in diff_text(), "SVN diff")
    message("Commit just a@b")
    command(ID.COMMIT)
    ready(svn.name, 1)
    assert run("svn", "status", cwd=svn).endswith("other.txt")
    assert "a@b" not in run("svn", "status", cwd=svn)
    assert workspace_key.as_posix() in ssh_lines()[-1], ssh_lines()[-1]
    assert global_key.as_posix() not in ssh_lines()[-1]
    write(svn / "new@file.txt", "scheduled addition\n")
    command(ID.REFRESH)
    ready(svn.name, 2)
    selection_with("Untracked")
    command(ID.PREPARE)
    wait(lambda: "A" in run("svn", "status", "new@file.txt@", cwd=svn) and enable(ID.REFRESH), "SVN add")
    edit(ID.WORKSPACE_KEYS, "Workspace SSH keys", "")
    selection_with("new@file")
    message("Added a file")
    command(ID.COMMIT)
    ready(svn.name, 1)
    assert global_key.as_posix() in ssh_lines()[-1], ssh_lines()[-1]
    (svn / "new@file.txt").unlink()
    command(ID.REFRESH)
    ready(svn.name, 2)
    selection_with("Missing")
    command(ID.PREPARE)
    wait(lambda: run("svn", "status", "new@file.txt@", cwd=svn).startswith("D") and enable(ID.REFRESH), "SVN mark deleted")


def drafts_and_shared_repository_settings():
    choose(ID.REPOSITORIES, 0)
    ready(git.name, 2)
    assert label(ID.MESSAGE) == "Draft for Git", label(ID.MESSAGE)
    message("")
    choose(ID.WORKSPACE, 0)
    wait(lambda: label(ID.TITLE) == "Personal", "workspace switch")
    edit(ID.OPEN_REPOSITORY, "Add local repository", git)
    ready(git.name, 2)
    command(ID.FETCH)
    wait(lambda: len([line for line in ssh_lines() if repository_key.as_posix() in line]) >= 2, "repository keys shared across workspaces")
    wait(lambda: enable(ID.REFRESH), "fetch finished")
    close()
    settings = saved_library()
    assert len(settings["workspaces"]) == 2
    assert len(settings["repository_ssh_keys"]) == 1
    assert len(settings["workspaces"][1]["repositories"]) == 2
    assert saved_session()["active_workspace"] == "Personal"


def slow_fetch_keeps_other_repositories_usable():
    start_at(git)
    ready(git.name, 2)
    assert send(control(ID.WORKSPACE), 0x147, 0, 0) == 0
    choose(ID.WORKSPACE, 1)
    ready(git.name, 2)
    wait(lambda: "Ready" in status() and enable(ID.FETCH) and saved_session()["active_workspace"] == "Development", "active workspace saved")
    delay = fixture / "ssh.log.delay"
    delay.touch()
    cleanups.append(lambda: delay.unlink(missing_ok=True))
    before_fetch = len(ssh_lines())
    command(ID.FETCH)
    wait(lambda: len(ssh_lines()) > before_fetch and not enable(ID.REFRESH), "slow fetch running")
    assert "Fetching " + git.name in status(), status()
    assert not any(enable(id) for id in BUSY_CONTROLS), [id for id in BUSY_CONTROLS if enable(id)]
    assert not any(menu_enabled(id) for id in BUSY_MENUS), [id for id in BUSY_MENUS if menu_enabled(id)]
    assert all(enable(id) for id in BROWSING_CONTROLS + (ID.WORKSPACE, ID.REPOSITORIES))
    command(ID.FETCH)
    command(ID.COMMIT)
    started = time.monotonic()
    choose(ID.REPOSITORIES, 1)
    ready(svn.name, 2)
    assert time.monotonic() - started < 2.5
    assert "Fetching " + git.name in status()
    assert enable(ID.CHANGES) and enable(ID.DIFF) and enable(ID.MESSAGE)
    choose(ID.REPOSITORIES, 0)
    wait(lambda: label(ID.TITLE) == git.name, "back to the busy repository")
    assert not enable(ID.COMMIT) and not enable(ID.REFRESH) and enable(ID.CHANGES)
    choose(ID.REPOSITORIES, 1)
    ready(svn.name, 2)
    delay.unlink()
    time.sleep(3)
    assert label(ID.TITLE) == svn.name and label(ID.LOCAL_PAGE) == "Local Changes (2)"


def bulk_svn_commit():
    run("svn", "revert", "other.txt", "new@file.txt@", cwd=svn)
    if not (svn / "new@file.txt").exists():
        run("svn", "update", cwd=svn)
    for index in range(430):
        write(svn / f"résumé-{index:04}-{'x' * 52}@test.txt", "bulk selection\n")
    command(ID.REFRESH)
    ready(svn.name, 430)
    command(ID.SELECT_ALL_CHANGES)
    wait(lambda: label(ID.COMMIT) == "Commit selected (430)" and enable(ID.PREPARE), "select all untracked files")
    command(ID.PREPARE)
    wait(lambda: enable(ID.REFRESH) and not enable(ID.PREPARE) and "Additions scheduled" in status(), "bulk SVN add")
    command(ID.SELECT_ALL_CHANGES)
    message("Bulk selection")
    wait(lambda: enable(ID.COMMIT) and label(ID.COMMIT) == "Commit selected (430)", "bulk commit enabled")
    command(ID.COMMIT)
    ready(svn.name, 0)
    assert not any((profile / ".temp").iterdir())


def large_untracked_repository():
    large = fixture / "Large project"
    git_repository(large)
    for index in range(10000):
        write(large / f"path-{index:05}.txt", "working file\n")
    command(ID.OPEN_REPOSITORY)
    box = dialog("Add local repository")
    set_text(child(box, 301), str(large))
    post(box, 0x111, IDOK, 0)
    ready(large.name, 10000)
    command(ID.PREPARE)
    wait(lambda: label(ID.COMMIT) == "Commit staged (1)" and enable(ID.REFRESH), "stage before the first commit")
    select(0, ID.STAGED)
    wait(lambda: enable(ID.UNSTAGE), "staged selection")
    command(ID.UNSTAGE)
    wait(lambda: label(ID.COMMIT) == "Commit staged (0)" and enable(ID.REFRESH), "unstage before the first commit")
    close()


def body():
    fake_ssh()
    git_repository(git, {tracked.name: "first\n"}, "Initial")
    g("config", "user.name", "Workspace Test", cwd=git)
    write(tracked, "staged contents\n")
    g("add", ".", cwd=git)
    write(tracked, "unstaged contents\n")
    write(git / "new file.txt", "new file\n")
    run("git", "init", "--bare", "-q", str(fixture / "git server"))
    g("remote", "add", "origin", "ssh://example.invalid/repo", cwd=git)
    run("svnadmin", "create", str(svn_store))
    env["SVN_SSH"] = (tools / "ssh.exe").as_posix()
    run("svn", "checkout", "svn+ssh://example.invalid/store", str(svn))
    env.pop("SVN_SSH")
    write(svn / "other.txt", "other\n")
    write(svn / "a@b.txt", "base\n")
    run("svn", "add", "other.txt", "a@b.txt@", cwd=svn)
    run("svn", "commit", "-m", "Initial", cwd=svn)
    write(svn / "a@b.txt", "first selected diff\n")
    write(svn / "other.txt", "left out\n")
    for key in (global_key, workspace_key, repository_key):
        write_private_key_fixture(key)
    run("icacls", str(global_key), "/grant", "*S-1-1-0:R")
    start_at()
    git_commit_stage_and_retry()
    keys_by_scope()
    svn_commits_over_ssh()
    drafts_and_shared_repository_settings()
    slow_fetch_keeps_other_repositories_usable()
    bulk_svn_commit()
    large_untracked_repository()


test(body)
