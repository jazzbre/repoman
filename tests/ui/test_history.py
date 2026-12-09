import datetime
from harness import *

atlas = fixture / "Atlas"
documentation = fixture / "Documentation"
archive = fixture / "Archive"
commit_number = 0
TITLES = ["Remember the last active project", "Restore the sidebar after a resize", "Keep open tabs in workspace order",
          "Add keyboard navigation to the project list", "Read project settings in the background", "Group related branches by prefix",
          "Cache file previews between selections", "Add a compact layout for small displays", "Restore the cursor after switching files",
          "Sort recent repositories by last opened", "Keep editor focus when a preview arrives", "Show author initials in history",
          "Use the repository name in activity details", "Preserve the scroll position across refreshes", "Show changed paths below the summary",
          "Add a shortcut for the working copy", "Keep split views aligned when scrolling"]


def source_file(name, content):
    write(atlas / name, content)


def commit(subject, description=""):
    global commit_number
    commit_number += 1
    stamp = (datetime.datetime(2026, 12, 4, 9, 10) + datetime.timedelta(minutes=17 * commit_number)).isoformat() + "+0100"
    env.update(GIT_AUTHOR_DATE=stamp, GIT_COMMITTER_DATE=stamp)
    g("add", "-A", cwd=atlas)
    g("commit", "-qm", subject, *(["-m", description] if description else []), cwd=atlas)


def config(index):
    profiles = {}
    for number, area in enumerate(("workspace", "history", "references", "preview", "editor", "navigation", "session", "appearance")):
        profiles[area] = {"enabled": True, "capacity": (number + 1) * 32, "refresh": "automatic", "cache": "session"}
    if index:
        profiles["history"].update(capacity=512, refresh="on-demand")
        profiles["references"].update(capacity=256)
        profiles["preview"].update(capacity=1024, cache="repository")
    return json.dumps(profiles, indent=2) + "\n"


def build_atlas():
    git_repository(atlas)
    g("config", "user.name", "Alex Morgan", cwd=atlas)
    g("config", "user.email", "alex@example.invalid", cwd=atlas)
    source_file("config/workspace.json", config(0))
    source_file("README.md", "# Atlas\n\nA desktop workspace for projects.\n")
    commit("Create the workspace library")
    for index, subject in enumerate(TITLES):
        source_file("docs/workspace.md", "# Workspace\n\n" + "\n".join("* " + entry for entry in TITLES[:index + 1]) + "\n")
        commit(subject)
        if index == 5:
            g("tag", "v0.3", cwd=atlas)
    g("switch", "-qc", "feature/navigation", cwd=atlas)
    source_file("src/navigation.rs", "pub const TAB_WIDTH: usize = 132;\n")
    commit("Restore the active repository tab")
    source_file("src/selection.rs", "pub const FIRST_ROW: usize = 0;\n")
    commit("Keep selection when navigating history")
    g("switch", "-q", "main", cwd=atlas)
    source_file("src/history.rs", "pub const PAGE_SIZE: usize = 100;\n")
    commit("Load the first page of history on demand")
    g("merge", "--no-ff", "feature/navigation", "-qm", "Merge repository navigation", cwd=atlas)
    historical_source = "pub const PAGE_SIZE: usize = 200;\n\npub fn history_limit(page: usize) -> usize {\n    page.saturating_mul(PAGE_SIZE)\n}\n"
    source_file("src/history.rs", historical_source)
    source_file("docs/history.md", "# Commit history\n\nOpen a revision to inspect its changed files.\n")
    commit("Read commit history in pages", "Keep the selected revision visible while the next page loads.")
    g("update-ref", "refs/remotes/origin/main", "HEAD", cwd=atlas)
    source_file("config/workspace.json", config(1))
    for name in ("appearance", "commands", "repository", "shortcuts", "storage", "viewport"):
        source_file("src/" + name + ".rs", "pub const ENABLED: bool = true;\n")
    source_file("src/history.rs", historical_source.replace("200", "256"))
    source_file("src/selection.rs", "pub const FIRST_ROW: usize = 1;\n")
    g("add", "src/appearance.rs", "src/selection.rs", cwd=atlas)


def build_documentation():
    svn_repository(documentation)
    write(documentation / "guides/overview.txt", "Revision one\n")
    s("add", "guides", cwd=documentation)
    s("commit", "-m", "Add the project guide", cwd=documentation)
    write(documentation / "guides/overview.txt", "Historical documentation\n")
    s("commit", "-m", "Revise the project guide", cwd=documentation)
    write(documentation / "guides/overview.txt", "Working copy documentation\n")


def build_archive():
    git_repository(archive)
    stream = bytearray()
    for number in range(225):
        subject = f"Archive entry {number}"
        stream.extend(f"commit refs/heads/main\ncommitter Archive <archive@example.invalid> {1700000000 + number} +0000\ndata {len(subject)}\n{subject}\n\n".encode())
    subprocess.run(["git", "fast-import", "--quiet"], input=bytes(stream), env=env, cwd=archive, check=True)


def git_history():
    select(0)
    wait(lambda: count(ID.SPLIT_NEW) > 8 and "config/workspace.json" in label(ID.DIFF_LABEL) and "Ready" in status(), "local split diff and idle")
    assert count(ID.SPLIT_OLD) == count(ID.SPLIT_NEW) and visible(ID.SPLIT_OLD) and not visible(ID.HISTORY_LIST) and not visible(ID.DIFF)
    drag(ID.SIDEBAR_DIVIDER, False, 70)
    drag(ID.FILES_DIVIDER, False, 70)
    drag(ID.STAGING_DIVIDER, True, 70)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) >= 21 and count(ID.REVISION_FILES) == 2 and "Keep the selected revision" in label(ID.REVISION_SUMMARY), "history and commit metadata")
    assert not visible(ID.CHANGES) and not visible(ID.SPLIT_OLD) and visible(ID.REVISION_SUMMARY)
    shot(main, "history-commit.png")
    drag(ID.INSPECTOR_DIVIDER, True, 70)
    command(ID.TAB_CHANGES)
    wait(lambda: visible(ID.DIFF) and "+# Commit history" in label(ID.DIFF), "revision changed file diff")
    select(1, ID.REVISION_FILES)
    wait(lambda: "+pub const PAGE_SIZE: usize = 200;" in label(ID.DIFF), "selected historical patch")
    command(ID.TAB_TREE)
    wait(lambda: count(ID.REVISION_FILES) == 4 and visible(ID.DIFF), "revision tree")
    select(3, ID.REVISION_FILES)
    command(ID.FILE_OPEN)
    wait(lambda: count(ID.REVISION_FILES) > 4, "expand src")
    select(4, ID.REVISION_FILES)
    wait(lambda: "pub const PAGE_SIZE: usize = 200;" in label(ID.DIFF), "historical blob")
    assert "256;" not in label(ID.DIFF)
    select(1, ID.HISTORY_LIST)
    command(ID.TAB_COMMIT)
    wait(lambda: "Merge repository navigation" in label(ID.REVISION_SUMMARY) and "PARENTS" in label(ID.REVISION_SUMMARY), "actual merge parents")


def branch_navigation():
    filter_references("navigation")
    time.sleep(0.5)
    focus_row(2)
    wait(lambda: "Keep selection when navigating history" in label(ID.REVISION_SUMMARY), "selected branch history")
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: "Read commit history in pages" in label(ID.REVISION_SUMMARY), "all refs restored")
    set_text(control(ID.REF_FILTER), "")
    select(1, ID.HISTORY_LIST)
    wait(lambda: "Merge repository navigation" in label(ID.REVISION_SUMMARY), "restore merge")


def svn_history():
    choose(ID.REPOSITORIES, 1)
    ready("Documentation", 1)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) >= 2 and "Revise the project guide" in label(ID.REVISION_SUMMARY), "SVN revision metadata")
    command(ID.TAB_CHANGES)
    wait(lambda: "+Historical documentation" in label(ID.DIFF), "SVN selected revision difference")
    command(ID.TAB_TREE)
    wait(lambda: count(ID.REVISION_FILES) == 1 and label(ID.DIFF_HEADER) == "guides" and not visible(ID.DIFF_MODE), "SVN directory")
    command(ID.FILE_OPEN)
    wait(lambda: count(ID.REVISION_FILES) == 2, "expand SVN tree")
    select(1, ID.REVISION_FILES)
    wait(lambda: "Historical documentation" in label(ID.DIFF), "SVN pinned file")
    assert "Working copy" not in label(ID.DIFF)


def commit_with_description():
    choose(ID.REPOSITORIES, 0)
    ready("Atlas", 9)
    wait(lambda: visible(ID.REVISION_SUMMARY) and "Merge repository navigation" in label(ID.REVISION_SUMMARY), "return to the inspected revision")
    command(ID.LOCAL_PAGE)
    select(0)
    wait(lambda: visible(ID.SPLIT_NEW) and count(ID.SPLIT_NEW) > 8, "restore local preview")
    command(ID.DIFF_MODE)
    wait(lambda: visible(ID.DIFF) and '"on-demand"' in label(ID.DIFF), "unified working diff")
    set_text(control(ID.MESSAGE), "Test the subject")
    set_text(control(ID.DESCRIPTION), "A separate description.")
    wait(lambda: enable(ID.COMMIT), "commit enabled")
    command(ID.COMMIT)
    wait(lambda: g("log", "-1", "--format=%B", cwd=atlas) == "Test the subject\n\nA separate description.", "subject and body committed")


def pagination_keeps_selection():
    choose(ID.REPOSITORIES, 2)
    ready("Archive", 0)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: visible(ID.LOAD_MORE) and count(ID.HISTORY_LIST) == 200 and "Archive entry 224" in label(ID.REVISION_SUMMARY), "first page")
    select(15, ID.HISTORY_LIST)
    wait(lambda: "Archive entry 209" in label(ID.REVISION_SUMMARY), "select before pagination")
    command(ID.LOAD_MORE)
    wait(lambda: count(ID.HISTORY_LIST) == 225 and not visible(ID.LOAD_MORE) and "Archive entry 209" in label(ID.REVISION_SUMMARY), "older page with the selection kept")


def body():
    build_atlas()
    build_documentation()
    build_archive()
    workspaces(("Development", [atlas, documentation, archive]))
    start_at(atlas)
    u.SetWindowPos(main, None, 25, 25, 1550, 900, 0x14)
    ready("Atlas", 9)
    git_history()
    branch_navigation()
    svn_history()
    commit_with_description()
    pagination_keeps_selection()


test(body)
