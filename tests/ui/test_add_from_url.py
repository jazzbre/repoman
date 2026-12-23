from harness import *

PROVIDER, PARENT, FOLDER, URL = ID.CHECKOUT_PROVIDER, ID.CHECKOUT_PARENT, ID.CHECKOUT_FOLDER, 301
GIT_DEPTH, SVN_DEPTH, DEPTH_LABEL = ID.CHECKOUT_DEPTH, ID.CHECKOUT_SVN_DEPTH, ID.CHECKOUT_DEPTH_LABEL
destination_parent = fixture / "copies with spaces"
target_git = destination_parent / "custom git"
target_svn = destination_parent / "store"
existing_repo = fixture / "existing"
git_server = fixture / "git server"
global_key = fixture / "global test key"
workspace_key = fixture / "workspace test key"
repository_key = fixture / "old repository key"


def roots(workspace_index):
    return [entry["root"] for entry in saved_library()["workspaces"][workspace_index].get("repositories", [])]


def form(kind, url, name=None):
    wait(lambda: menu_enabled(ID.ADD_FROM_URL), "Add from URL enabled")
    command(ID.ADD_FROM_URL)
    box = dialog("Add from URL")
    send(child(box, PROVIDER), 0x14E, kind, 0)
    send(box, 0x111, PROVIDER | (1 << 16), child(box, PROVIDER))
    assert text(child(box, IDOK)) == ["Clone", "Check out"][kind]
    set_text(child(box, URL), url)
    set_text(child(box, PARENT), str(destination_parent))
    if name:
        set_text(child(box, FOLDER), name)
    return box


def remembered_form():
    command(ID.ADD_FROM_URL)
    box = dialog("Add from URL")
    provider = combo_items(box, PROVIDER)
    return box, provider[0][provider[1]], text(child(box, GIT_DEPTH)), combo_items(box, SVN_DEPTH)[1], text(child(box, PARENT)), text(child(box, IDOK))


def repository_with_a_lost_file():
    folder = git_repository(fixture / "lost file")
    g("update-index", "--add", "--cacheinfo", f"100644,{'1' * 40},lost.txt", cwd=folder)
    commit = g("commit-tree", "-m", "lost file", g("write-tree", "--missing-ok", cwd=folder), cwd=folder)
    g("update-ref", "HEAD", commit, cwd=folder)
    return folder


def body():
    destination_parent.mkdir()
    git_repository(existing_repo, {"readme.txt": "git contents\n"}, "initial")
    git_commit(existing_repo, "second", {"second.txt": "second\n"})
    git_commit(existing_repo, "third", {"third.txt": "third\n"})
    run("git", "clone", "-q", "--bare", str(existing_repo), str(git_server))
    run("svnadmin", "create", str(store))
    seed = fixture / "svn-seed"
    write(seed / "example.txt", "svn contents\n")
    write(seed / "nested" / "inner.txt", "nested\n")
    run("svn", "import", "-qm", "first revision", str(seed), store.as_uri())
    for path in (global_key, workspace_key, repository_key):
        write(path, "fake identity for the local test transport")
    ssh_log = fake_ssh(git_server)
    delay = Path(str(ssh_log) + ".delay")
    library.write_text(json.dumps({"ssh_keys": [str(global_key)], "repository_ssh_keys": {str(existing_repo): [str(repository_key)]},
                                   "workspaces": [{"name": "Projects", "repositories": [{"kind": "Git", "root": str(existing_repo)}],
                                                   "ssh_keys": [str(workspace_key)]}, {"name": "Second"}]}), encoding="utf8")
    start_at(existing_repo)
    settled()
    box, *fields = remembered_form()
    assert fields == ["Git", "", 0, os.environ["USERPROFILE"], "Clone"], fields
    assert text(child(box, URL)) == "" and text(child(box, FOLDER)) == ""
    answer(box, IDCANCEL)

    box = form(0, "ssh://offline.invalid/repository.git")
    assert text(child(box, FOLDER)) == "repository"
    set_text(child(box, FOLDER), "custom git")
    set_text(child(box, URL), "tester@offline.invalid:renamed.git")
    assert text(child(box, FOLDER)) == "custom git", "a typed folder name is kept"
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Second", "switch workspace while the form is open")
    delay.touch()
    answer(box)
    wait(lambda: "Cloning custom git into Projects" in status(), "background clone in the source workspace")
    wait(lambda: ssh_log.exists(), "local SSH probe started")
    assert target_git.exists() and not (target_git / "readme.txt").exists() and str(target_git) not in roots(0), "clone goes straight into its folder"
    assert enable(ID.WORKSPACE) and label(ID.TITLE) == "Second" and menu_enabled(ID.ADD_FROM_URL)
    choose(ID.WORKSPACE, 0)
    ready(existing_repo.name)
    assert enable(ID.REFRESH) and enable(ID.CHANGES) and not menu_enabled(ID.REMOVE_WORKSPACE)
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Second", "switch back during clone")
    delay.unlink()
    wait(lambda: (target_git / "readme.txt").exists() and str(target_git) in roots(0), "Git clone saved in Projects")
    assert (target_git / "readme.txt").read_text() == "git contents\n"
    assert label(ID.TITLE) == "Second" and not roots(1)
    logs = ssh_log.read_text().replace("\\", "/")
    assert workspace_key.as_posix() in logs and global_key.as_posix() not in logs and repository_key.as_posix() not in logs, logs

    box = form(1, "svn+ssh://offline.invalid/store")
    assert text(child(box, FOLDER)) == "store"
    answer(box)
    ready(target_svn.name, 0)
    assert (target_svn / "example.txt").read_text() == "svn contents\n"
    assert Path(s("info", "--show-item", "wc-root", cwd=target_svn)) == target_svn
    logs = [line.replace("\\", "/") for line in ssh_log.read_text().splitlines() if "svnserve" in line]
    assert logs and all(global_key.as_posix() in line and workspace_key.as_posix() not in line for line in logs), logs
    wait(lambda: str(target_svn) in roots(1), "SVN saved in Second")

    before = list(roots(1))
    answer(form(0, git_server.as_uri(), "cancelled"), IDCANCEL)
    assert not (destination_parent / "cancelled").exists()
    answer(form(1, store.as_uri(), "store"))
    wait(lambda: "already exists" in status(), "existing destination rejected")
    assert roots(1) == before and (target_svn / "example.txt").read_text() == "svn contents\n"

    unfinished = destination_parent / "unfinished"
    answer(form(0, str(repository_with_a_lost_file()), unfinished.name))
    wait(lambda: "Clone failed for unfinished in Second. Kept the unfinished download in" in status(), "downloaded commits kept")
    assert g("log", "--format=%s", cwd=unfinished) == "lost file" and roots(1) == before

    broken = fixture / "absent"
    answer(form(0, broken.as_uri(), "can retry"))
    wait(lambda: "Clone failed" in status(), "clone failure")
    assert not (destination_parent / "can retry").exists()
    answer(form(1, broken.as_uri(), "can retry"))
    wait(lambda: "Check out failed" in status(), "checkout failure")
    assert roots(1) == before and not (destination_parent / "can retry").exists()
    answer(form(0, git_server.as_uri(), "can retry"))
    ready("can retry", 0)
    choose(ID.WORKSPACE, 0)
    ready("custom git", 0)
    close()
    start_at(target_git)
    ready("custom git", 0)
    choose(ID.WORKSPACE, 1)
    ready("can retry", 0)

    box = form(0, git_server.as_uri(), "shallow")
    assert u.IsWindowVisible(child(box, GIT_DEPTH)) and not u.IsWindowVisible(child(box, SVN_DEPTH))
    assert text(child(box, GIT_DEPTH)) == "" and text(child(box, DEPTH_LABEL)).startswith("History &depth")
    set_text(child(box, GIT_DEPTH), "1")
    shot(box, "add-from-url-depth.png")
    answer(box)
    ready("shallow", 0)
    shallow = destination_parent / "shallow"
    assert g("rev-parse", "--is-shallow-repository", cwd=shallow) == "true"
    assert g("rev-list", "--count", "HEAD", cwd=shallow) == "1"
    box, *fields = remembered_form()
    assert fields == ["Git", "1", 0, str(destination_parent), "Clone"], fields
    assert text(child(box, URL)) == "" and text(child(box, FOLDER)) == ""
    answer(box, IDCANCEL)

    box = form(1, store.as_uri(), "svn files")
    assert u.IsWindowVisible(child(box, SVN_DEPTH)) and not u.IsWindowVisible(child(box, GIT_DEPTH))
    options, selected = combo_items(box, SVN_DEPTH)
    assert options == ["Full", "Immediate children", "Files only", "Empty"] and selected == 0, options
    choose_combo(box, SVN_DEPTH, options.index("Files only"))
    answer(box)
    ready("svn files", 0)
    svn_files = destination_parent / "svn files"
    assert (svn_files / "example.txt").exists() and not (svn_files / "nested").exists()
    assert "<depth>files</depth>" in s("info", "--xml", cwd=svn_files)
    box, *fields = remembered_form()
    assert fields == ["SVN", "1", 2, str(destination_parent), "Check out"], fields
    assert u.IsWindowVisible(child(box, SVN_DEPTH)) and not u.IsWindowVisible(child(box, GIT_DEPTH))
    shot(box, "add-from-url-remembered.png")
    answer(box, IDCANCEL)


test(body)
