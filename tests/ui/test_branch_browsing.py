from harness import *

repository = fixture / "Branches"
other = fixture / "Other"
trace = fixture / "git-commands"
real_git = shutil.which("git.exe")
FIRST_BRANCH_ROW = 1


def branch_row(name):
    return FIRST_BRANCH_ROW + int(name[1:])


def hold(name):
    (fixture / ("hold-" + name)).touch()


def entered(name):
    wait(lambda: (fixture / ("entered-" + name)).exists(), "paused log for " + name)


def release(name):
    (fixture / ("hold-" + name)).unlink(missing_ok=True)


def check_history(number, rows):
    marker = f"Commit {number:03}"
    wait(lambda: marker in label(ID.REVISION_SUMMARY) and count(ID.HISTORY_LIST) == rows and count(ID.REVISION_FILES) == 1 and "Ready" in status(), marker)


def check_sidebar(selected, expected_rows, first_visible):
    assert reference_rows() == expected_rows, (reference_rows(), expected_rows)
    assert selected_row(ID.REFS) == selected, (selected_row(ID.REFS), selected)
    assert top_row() == first_visible, (top_row(), first_visible)


def choose_branch(name):
    select_row_now(branch_row(name))


def build_repository():
    git_repository(repository)
    stream = bytearray()
    for number in range(220):
        message, contents = f"Commit {number:03}", f"version {number}\n"
        stream.extend(f"commit refs/heads/main\nmark :{number + 1}\ncommitter Test <test@example.invalid> {1700000000 + number} +0000\n"
                      f"data {len(message)}\n{message}\nM 100644 inline version.txt\ndata {len(contents)}\n{contents}\n".encode())
    subprocess.run([real_git, "fast-import", "--quiet"], input=bytes(stream), env=env, cwd=repository, check=True)
    g("reset", "--hard", cwd=repository)
    head, near, old = (g("rev-parse", revision, cwd=repository) for revision in ("HEAD", "HEAD~3", "HEAD~210"))
    targets = {f"b{number:03}": head for number in range(100)}
    targets.update(b049=old, b050=near, b051=near)
    updates = "".join(f"create refs/heads/{name} {oid}\n" for name, oid in targets.items())
    subprocess.run([real_git, "update-ref", "--stdin"], input=updates.encode(), env=env, cwd=repository, check=True, stdout=subprocess.DEVNULL)
    return old


def body():
    old = build_repository()
    git_repository(other)
    workspaces(("Tests", [repository, other]))
    build_tool("branch_log_gate.rs", "git")
    env.update(BRANCH_TEST_DIR=str(fixture), BRANCH_REAL_GIT=real_git)
    start_at(repository)
    command(ID.HISTORY_PAGE_BUTTON)
    check_history(219, 200)
    wait(lambda: reference_rows() > 101, "101 branches listed")
    rows = reference_rows()
    send(control(ID.REFS), 0x1013, 45, 0)
    first_visible = top_row()
    before = trace.read_text()

    hold("b049")
    hold("b050")
    choose_branch("b049")
    entered("b049")
    assert count(ID.HISTORY_LIST) == 200 and "Commit 219" in label(ID.REVISION_SUMMARY), "older history stays while the new one loads"
    check_sidebar(branch_row("b049"), rows, first_visible)
    choose_branch("b050")
    release("b049")
    entered("b050")
    assert count(ID.HISTORY_LIST) == 200 and "Commit 219" in label(ID.REVISION_SUMMARY), "a superseded log is never shown"
    check_sidebar(branch_row("b050"), rows, first_visible)
    release("b050")
    check_history(216, 200)
    check_sidebar(branch_row("b050"), rows, first_visible)
    select(5, ID.HISTORY_LIST)
    choose_branch("b051")
    check_history(216, 200)

    choose_branch("b049")
    check_history(9, 10)
    assert not visible(ID.LOAD_MORE)
    command(ID.HISTORY_PAGE_BUTTON)
    check_history(219, 200)
    assert visible(ID.LOAD_MORE) and selected_row(ID.REFS) == -1

    g("branch", "-D", "b049", cwd=repository)
    choose_branch("b049")
    wait(lambda: "fatal:" in status(), "failed selected ref")
    assert count(ID.HISTORY_LIST) == 200 and "Commit 219" in label(ID.REVISION_SUMMARY)
    g("branch", "b049", old, cwd=repository)
    choose_branch("b051")
    check_history(216, 200)
    choose_branch("b049")
    check_history(9, 10)
    browsing = trace.read_text()[len(before):]
    assert "for-each-ref" not in browsing and "stash list" not in browsing, "browsing never reloads the references"
    assert g("symbolic-ref", "--short", "HEAD", cwd=repository) == "main"

    g("branch", "just-added", cwd=repository)
    command(ID.REFRESH)
    wait(lambda: reference_rows() == rows + 1 and "Ready" in status(), "F5 lists the new branch")

    (fixture / "entered-b050").unlink(missing_ok=True)
    hold("b050")
    choose_branch("b050")
    entered("b050")
    choose(ID.REPOSITORIES, 1)
    ready(other.name)
    release("b050")
    wait(lambda: "Ready" in status(), "log in the inactive tab completes")
    assert label(ID.TITLE) == other.name
    if visible(ID.REVISION_SUMMARY):
        assert "Commit 216" not in label(ID.REVISION_SUMMARY)
    choose(ID.REPOSITORIES, 0)
    ready(repository.name)
    check_history(216, 200)
    command(ID.LOCAL_PAGE)
    wait(lambda: visible(ID.CHANGES), "local view")
    choose(ID.REPOSITORIES, 1)
    ready(other.name)
    choose(ID.REPOSITORIES, 0)
    ready(repository.name)
    settled()
    assert visible(ID.CHANGES) and not visible(ID.HISTORY_LIST)


test(body)
