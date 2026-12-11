from harness import *

u.GetDpiForWindow.argtypes = [w.HWND]

RECENT_REGEX_MARK = "\t.*"


def click_search_button(id, from_right):
    box = control(id)
    area = w.RECT()
    u.GetClientRect(box, c.byref(area))
    width = 22 * u.GetDpiForWindow(box) // 96
    x = area.right - 1 - width * from_right - width // 2
    y = area.bottom // 2
    post(box, 0x201, 1, x | (y << 16))
    post(box, 0x202, 0, x | (y << 16))


def focus(id):
    send(main, 0x28, control(id), 1)
    time.sleep(0.2)


def remember_with_enter(id, value):
    set_text(control(id), value)
    focus(id)
    key(control(id), VK.RETURN)


def recent(name):
    return saved_library().get("searches", {}).get(name, [])


def recent_texts(name):
    return [entry["text"] for entry in recent(name)]


def open_recent(id, alt=False):
    focus(id)
    if alt:
        post(control(id), 0x104, VK.DOWN, 1 << 29 | 1)
        post(control(id), 0x105, VK.DOWN, 0xC0000001 | 1 << 29)
    else:
        key(control(id), VK.DOWN)
    return menu_entries(wait(popup, "recent searches list"))


def body():
    repository = git_repository(fixture / "Recent", {"main.rs": "one\n", "notes.md": "one\n"}, "init")
    for branch in ["feature/alpha", "feature/beta", "release/one"]:
        g("branch", branch, cwd=repository)
    write(repository / "main.rs", "two\n")
    write(repository / "notes.md", "two\n")
    workspaces(("W", [repository]))
    start_at(repository)
    settled()
    groups_only = 4
    wait(lambda: reference_rows() > groups_only, "references listed")

    set_text(control(ID.REF_FILTER), "^release|alpha$")
    wait(lambda: reference_rows() == groups_only, "plain text matches nothing")
    click_search_button(ID.REF_FILTER, 1)
    wait(lambda: saved_library().get("searches", {}).get("reference_regex") is True, "reference regex saved")
    wait(lambda: reference_rows() > groups_only, "regex matches release and alpha")
    matched = reference_rows()

    set_text(control(ID.REF_FILTER), "release(")
    time.sleep(0.5)
    assert reference_rows() == matched, "an invalid pattern keeps the last list"
    shot(main, "recent-references-invalid.png", [ID.REF_FILTER, ID.REFS])

    remember_with_enter(ID.REF_FILTER, "^release|alpha$")
    wait(lambda: recent("references") == [{"text": "^release|alpha$", "regex": True}], "Enter remembers the search")
    remember_with_enter(ID.REF_FILTER, "release(")
    time.sleep(0.5)
    assert recent_texts("references") == ["^release|alpha$"], "invalid patterns are not remembered"

    click_search_button(ID.REF_FILTER, 1)
    wait(lambda: saved_library().get("searches", {}).get("reference_regex") is not True, "reference regex off")
    for index in range(12):
        remember_with_enter(ID.REF_FILTER, f"branch{index}")
        wait(lambda: recent_texts("references")[:1] == [f"branch{index}"], f"remembered branch{index}")
    texts = recent_texts("references")
    assert texts == [f"branch{index}" for index in range(11, 1, -1)], texts
    remember_with_enter(ID.REF_FILTER, "BRANCH5")
    wait(lambda: recent_texts("references")[0] == "BRANCH5", "re-used entry moves to the top")
    texts = recent_texts("references")
    assert len(texts) == 10 and "branch5" not in texts, texts

    set_text(control(ID.FILE_FILTER), "main")
    focus(ID.FILE_FILTER)
    focus(ID.CHANGES)
    wait(lambda: recent("files") == [{"text": "main", "regex": False}], "losing focus remembers the file filter")

    set_text(control(ID.FILE_FILTER), r"\.md$")
    click_search_button(ID.FILE_FILTER, 1)
    wait(lambda: saved_library().get("file_list", {}).get("regex_filter") is True, "file regex on")
    remember_with_enter(ID.FILE_FILTER, r"\.md$")
    wait(lambda: recent_texts("files") == [r"\.md$", "main"], "regex file filter remembered")

    menu = open_recent(ID.FILE_FILTER)
    names = labels(menu)
    assert names == {ID.RECENT_SEARCH_PICK: r"\.md$" + RECENT_REGEX_MARK, ID.RECENT_SEARCH_PICK + 1: "main"}, names
    shot(main, "recent-files-list.png")
    click(menu, ID.RECENT_SEARCH_PICK + 1)
    wait(lambda: label(ID.FILE_FILTER) == "main", "picked entry fills the box")
    wait(lambda: saved_library().get("file_list", {}).get("regex_filter") is not True, "picked entry restores its regex state")
    wait(lambda: count() == 1, "picked filter applies")
    wait(lambda: recent_texts("files") == ["main", r"\.md$"], "picked entry moves to the top")

    menu = open_recent(ID.REF_FILTER, alt=True)
    assert labels(menu)[ID.RECENT_SEARCH_PICK] == "BRANCH5", labels(menu)
    dismiss_menu()

    click_search_button(ID.FILE_FILTER, 0)
    menu = menu_entries(wait(popup, "list from the button"))
    assert labels(menu)[ID.RECENT_SEARCH_PICK] == "main", labels(menu)
    dismiss_menu()

    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: visible(ID.HISTORY_SEARCH), "history search visible")
    menu = open_recent(ID.HISTORY_SEARCH)
    assert labels(menu) == {0: "No recent searches"}, labels(menu)
    dismiss_menu()
    remember_with_enter(ID.HISTORY_SEARCH, "init")
    wait(lambda: recent_texts("history") == ["init"], "history search remembered")


test(body)
