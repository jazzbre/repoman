from harness import *

u.GetDpiForWindow.argtypes = [w.HWND]


def type_filter(value):
    set_text(control(ID.FILE_FILTER), value)


def click_filter_button(from_right):
    box = control(ID.FILE_FILTER)
    area = w.RECT()
    u.GetClientRect(box, c.byref(area))
    width = 22 * u.GetDpiForWindow(box) // 96
    x = area.right - 1 - width * from_right - width // 2
    y = area.bottom // 2
    post(box, 0x201, 1, x | (y << 16))
    post(box, 0x202, 0, x | (y << 16))


def headings(unstaged, staged):
    wait(lambda: label(ID.CHANGES_LABEL) == unstaged and label(ID.STAGED_LABEL) == staged,
         f"headings {unstaged!r} {staged!r}, now {label(ID.CHANGES_LABEL)!r} {label(ID.STAGED_LABEL)!r}")


def body():
    files = ["src/app/main.rs", "src/app/util.rs", "docs/readme.md", "tests/test_main.py", "src/lib.rs"]
    repository = git_repository(fixture / "Filter", {name: "one\n" for name in files}, "init")
    for name in files:
        write(repository / name, "two\n")
    g("add", "src/lib.rs", cwd=repository)
    workspaces(("W", [repository]))
    start_at(repository)
    headings("Unstaged (4)", "Staged (1)")
    assert enable(ID.FILE_FILTER) and visible(ID.FILE_FILTER)

    command(ID.SELECT_ALL_CHANGES)
    wait(lambda: selected_count() == 4, "all unstaged selected")
    type_filter("MAIN")
    headings("Unstaged (2 of 4)", "Staged (0 of 1)")
    wait(lambda: count() == 2 and selected_count() == 2, "plain case-insensitive filter shows two rows and keeps them selected")
    shot(main, "filter-plain.png", [ID.FILE_FILTER, ID.CHANGES])

    type_filter(r"^src/.*\.rs$")
    headings("Unstaged (0 of 4)", "Staged (0 of 1)")
    click_filter_button(0)
    headings("Unstaged (2 of 4)", "Staged (1 of 1)")
    wait(lambda: saved_library().get("file_list", {}).get("regex_filter") is True, "regex toggle saved")
    shot(main, "filter-regex.png", [ID.FILE_FILTER, ID.CHANGES])

    type_filter("src/(")
    headings("Unstaged (4)", "Staged (1)")
    wait(lambda: "Invalid search pattern" in status(), "error in the status bar")

    type_filter("main")
    command(ID.VIEW_TREE)
    wait(lambda: count() == 5, f"tree shows matching folders only, rows={count()}")
    shot(main, "filter-tree.png", [ID.FILE_FILTER, ID.CHANGES])
    command(ID.VIEW_LIST)

    click_filter_button(1)
    headings("Unstaged (4)", "Staged (1)")
    assert label(ID.FILE_FILTER) == ""
    wait(lambda: count() == 4, "clearing restores the list")


test(body)
