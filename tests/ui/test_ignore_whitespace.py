from harness import *


def shown_line(text):
    return any(line.endswith(text) for line in diff_lines())


def shows(*lines):
    return lambda: all(map(shown_line, lines))


def toggle(expected, *shown, hidden=()):
    command(ID.IGNORE_WHITESPACE)
    wait(lambda: saved_library().get("diff", {}).get("ignore_whitespace", False) == expected, f"ignore whitespace saved as {expected}")
    wait(lambda: shows(*shown)() and not any(map(shown_line, hidden)), f"diff shows {shown} without {hidden}, now {diff_lines()}")
    settled()


def open_file(path, *shown):
    names = paths()
    chosen(names.index(path))
    wait(shows(*shown), f"{path} shows {shown}, now {diff_lines()}")
    settled()


def line_actions(needle):
    menu = diff_menu_at_line(line_of(needle))
    names = labels(menu)
    dismiss_menu()
    return {MENU.PrimaryLines, MENU.DiscardLines} & set(names)


def local_changes(repository):
    ready(repository.name, 2)
    unified_diff()
    open_file("mixed.txt", "-first", "+  first", "-second", "+changed")
    actions = line_actions("+changed")
    assert actions, "changed lines can be staged or discarded"
    toggle(True, "-second", "+changed", hidden=["+  first", "-first"])
    assert "Whitespace ignored" in label(ID.DIFF_LABEL), label(ID.DIFF_LABEL)
    assert not line_actions("+changed"), "a diff without the whitespace changes cannot be staged"
    open_file("spaces.txt", "No differences apart from whitespace.")
    toggle(False, "-first", "+  first")
    assert "Whitespace ignored" not in label(ID.DIFF_LABEL), label(ID.DIFF_LABEL)
    open_file("mixed.txt", "+  first", "+changed")
    assert line_actions("+changed") == actions


def history():
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) >= 2, "history loaded")
    select(0, ID.HISTORY_LIST)
    command(ID.TAB_CHANGES)
    wait(shows("-first", "+    first"), "whitespace change of the last commit")
    settled()
    toggle(True, "No differences apart from whitespace.")
    toggle(False, "-first", "+    first")
    command(ID.LOCAL_PAGE)
    wait(lambda: visible(ID.CHANGES), "local changes shown")
    settled()


def body():
    lines = "first\nsecond\n"
    committed = {"mixed.txt": lines, "spaces.txt": lines, "history.txt": lines}
    repository = git_repository(fixture / "Git spaces", committed)
    git_commit(repository, "indent", {"history.txt": "    first\nsecond\n"})
    working_copy = svn_repository(files=committed)
    write(working_copy / "history.txt", "    first\nsecond\n")
    s("commit", "-qm", "indent")
    s("update", "-q")
    for folder in [repository, working_copy]:
        write(folder / "mixed.txt", "  first\nchanged\n")
        write(folder / "spaces.txt", "  first\nsecond\n")
    workspaces(("W", [repository, working_copy]))
    start_at(repository)
    local_changes(repository)
    history()
    choose(ID.REPOSITORIES, 1)
    local_changes(working_copy)
    history()


test(body)
