from harness import *

FIELD = ID.FIRST_FIELD_ID
LB_SETSEL, LB_GETSEL, LB_GETCOUNT, LB_GETTEXT = 0x185, 0x187, 0x18B, 0x189


def checklist(box, id):
    handle = child(box, id)
    items = []
    for index in range(send(handle, LB_GETCOUNT, 0, 0)):
        buffer = c.create_unicode_buffer(256)
        send(handle, LB_GETTEXT, index, c.addressof(buffer))
        items.append((buffer.value, send(handle, LB_GETSEL, index, 0) > 0))
    return items


def tick(box, id, row, value):
    send(child(box, id), LB_SETSEL, 1 if value else 0, row)


def upstream_of(branch):
    return run("git", "rev-parse", "--abbrev-ref", branch + "@{u}", cwd=git, check=False)


def local_branches():
    return set(g("branch", "--format=%(refname:short)").splitlines())


def origin_branches(origin):
    return set(run("git", "--git-dir", str(origin), "branch", "--format=%(refname:short)").splitlines())


def header_menu(filter_text, row=0):
    command(ID.REFRESH)
    settled()
    filter_references(filter_text)
    time.sleep(0.5)
    focus_row(row)
    wait(lambda: selected_row(ID.REFS) == row, "group header selected")
    settled()
    return menu_at(ID.REFS)


def shows_subject(subject):
    paragraphs = label(ID.REVISION_SUMMARY).replace("\r", "").split("\n\n")
    return len(paragraphs) > 2 and paragraphs[2].split("\n")[0] == subject


def revision_file_menu(subject):
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) > 0, "history rows")
    settled()
    for row in range(count(ID.HISTORY_LIST)):
        set_item_state(ID.HISTORY_LIST, -1, 0, 0x3)
        set_item_state(ID.HISTORY_LIST, row, 0x3, 0x3)
        try:
            wait(lambda: shows_subject(subject), "summary of " + subject, 1)
            break
        except AssertionError:
            continue
    else:
        raise AssertionError("no history row for " + subject)
    settled()
    command(ID.TAB_CHANGES)
    wait(lambda: count(ID.REVISION_FILES) == 1, "changed file of the commit")
    focus_row(0, ID.REVISION_FILES)
    return menu_at(ID.REVISION_FILES)


def open_file_history(subject, path, rows, selected):
    menu = revision_file_menu(subject)
    assert labels(menu)[MENU.History] == "File History", labels(menu)
    click(menu, MENU.History)
    wait(lambda: label(ID.SIDEBAR_TITLE) == "File history · " + path, "file history of " + path)
    wait(lambda: count(ID.HISTORY_LIST) == rows and selected_row(ID.HISTORY_LIST) == selected, "clicked commit selected in file history")
    wait(lambda: shows_subject(subject), "summary of " + subject)


def body():
    git_repository(git, {"a.txt": "one\n"}, "c1")
    g("config", "core.autocrlf", "false")
    origin = fixture / "origin.git"
    run("git", "init", "-q", "--bare", str(origin))
    g("remote", "add", "origin", str(origin))
    g("push", "-q", "-u", "origin", "main")
    g("branch", "merged-feature")
    g("push", "-q", "-u", "origin", "merged-feature")
    for name in ("gone-feature", "live-feature", "unmerged-local"):
        g("switch", "-q", "-c", name, "main")
        git_commit(git, name, {f"{name}.txt": name + "\n"})
    g("push", "-q", "-u", "origin", "gone-feature", "live-feature")
    run("git", "--git-dir", str(origin), "branch", "-D", "gone-feature")
    g("switch", "-q", "live-feature")
    git_commit(git, "live-feature-2", {"live-feature.txt": "two\n"})
    g("switch", "-q", "main")
    git_commit(git, "c2", {"a.txt": "two\n"})
    g("fetch", "-q", "--prune", "origin")
    g("tag", "v1")
    g("push", "-q", "origin", "v1")
    g("tag", "v2")
    write(git / "a.txt", "local edit\n")
    svn_repository(svn, {"s.txt": "first\n"})
    write(svn / "s.txt", "second\n")
    s("commit", "-q", "-m", "second", str(svn))
    s("update", "-q", str(svn))
    write(svn / "s.txt", "local\n")
    workspaces(("Tests", [git, svn]))
    start_at(git)
    ready(git.name, 1)

    click(branch_menu("unmerged-local"), MENU.SetUpstream)
    box = dialog("Set upstream")
    options, selected = combo_items(box, FIELD)
    assert options[selected] == "(None)" and "origin/live-feature" in options, options
    choose_combo(box, FIELD, options.index("origin/live-feature"))
    answer(box)
    wait(lambda: upstream_of("unmerged-local") == "origin/live-feature", "upstream set")
    click(branch_menu("unmerged-local"), MENU.SetUpstream)
    box = dialog("Set upstream")
    options, selected = combo_items(box, FIELD)
    assert options[selected] == "origin/live-feature", options
    choose_combo(box, FIELD, 0)
    answer(box)
    wait(lambda: upstream_of("unmerged-local") == "", "upstream removed")

    menu = header_menu("live-feature")
    assert {MENU.PushBranches, MENU.CleanUpBranches} <= set(labels(menu)), labels(menu)
    click(menu, MENU.PushBranches)
    box = dialog("Push branches")
    items = checklist(box, FIELD)
    assert items == [
        ("live-feature  →  origin/live-feature  (1 ahead)", True),
        ("main  →  origin/main  (1 ahead)", True),
        ("unmerged-local  →  origin/unmerged-local  (not pushed yet)", False),
    ], items
    shot(box, "branch-tools-push-branches.png")
    answer(box)
    wait(lambda: all(run("git", "--git-dir", str(origin), "rev-parse", name) == g("rev-parse", name) for name in ("live-feature", "main")), "branches pushed")

    menu = header_menu("v2", 2)
    assert MENU.PushTags in labels(menu), labels(menu)
    click(menu, MENU.PushTags)
    box = dialog("Push tags")
    wait(lambda: checklist(box, FIELD + 1), "tags listed")
    items = checklist(box, FIELD + 1)
    assert items == [("v1", False), ("v2  (not on origin)", True)], items
    answer(box)
    wait(lambda: "v2" in run("git", "--git-dir", str(origin), "tag").splitlines(), "missing tag pushed")

    click(header_menu("feature"), MENU.CleanUpBranches)
    box = dialog("Clean up branches")
    wait(lambda: checklist(box, FIELD), "branches listed")
    items = dict(checklist(box, FIELD))
    assert items == {
        "gone-feature  (upstream gone, not merged)": True,
        "live-feature": False,
        "merged-feature  (merged)": True,
        "unmerged-local": False,
    }, items
    shot(box, "branch-tools-clean-up.png")
    set_checked(box, FIELD + 1, True)
    answer(box)
    wait(lambda: local_branches() == {"main", "live-feature", "unmerged-local"}, "stale branches deleted")
    assert origin_branches(origin) == {"main", "live-feature"}, origin_branches(origin)

    menu = branch_menu("origin/live-feature", 3)
    assert labels(menu)[MENU.Delete] == "Delete origin/live-feature…", labels(menu)
    click(menu, MENU.Delete)
    confirm(answer=IDYES)
    wait(lambda: origin_branches(origin) == {"main"}, "remote branch deleted")
    wait(lambda: "Deleted live-feature on origin" in status(), status())
    assert "live-feature" in local_branches(), "the local branch stays"

    filter_references("")
    menu = revision_file_menu("c2")
    assert {MENU.RestoreFileVersion, MENU.RestoreFileParent} <= set(labels(menu)), labels(menu)
    assert labels(menu)[MENU.RestoreFileParent].startswith("Restore Version from "), labels(menu)
    click(menu, MENU.RestoreFileParent)
    confirm(answer=IDYES)
    wait(lambda: (git / "a.txt").read_text() == "one\n", "version before the commit restored")
    click(revision_file_menu("c2"), MENU.RestoreFileVersion)
    confirm(answer=IDYES)
    wait(lambda: (git / "a.txt").read_text() == "two\n", "version of the commit restored")
    open_file_history("c1", "a.txt", 2, 1)

    choose(ID.REPOSITORIES, 1)
    ready(svn.name, 1)
    click(revision_file_menu("second"), MENU.RestoreFileParent)
    confirm(answer=IDYES)
    wait(lambda: (svn / "s.txt").read_text() == "first\n", "SVN version before the revision restored")
    open_file_history("second", "s.txt", 2, 0)


test(body)
