from harness import *


def shortcut(code, *modifiers, expect, description, focus=ID.CHANGES):
    send(main, 0x28, control(focus), 1)
    with held(VK.CONTROL, *modifiers):
        key(control(focus), code if isinstance(code, int) else ord(code))
        wait(expect, description)


def staged(repository):
    return run("git", "diff", "--cached", "--name-only", cwd=repository).split()


def repository_shortcuts():
    for name, *modifiers in [("Second",), ("Third",), ("First",), ("Third", VK.SHIFT), ("Second", VK.SHIFT), ("First", VK.SHIFT)]:
        shortcut(VK.TAB, *modifiers, expect=lambda: label(ID.TITLE) == name, description=f"Ctrl+Tab to {name}")
        settled()


def staging_shortcuts(repository):
    ready("First", 2)
    assert menu_enabled(ID.STAGE_ALL) and not menu_enabled(ID.UNSTAGE_ALL)
    menu = menu_at(ID.LOCAL_PAGE)
    assert labels(menu)[MENU.StageAll].startswith("Stage All"), labels(menu)
    dismiss_menu()
    shortcut("S", VK.SHIFT, expect=lambda: staged(repository) == ["fresh.txt", "one.txt"], description="Ctrl+Shift+S stages everything")
    settled()
    wait(lambda: menu_enabled(ID.UNSTAGE_ALL) and not menu_enabled(ID.STAGE_ALL), "only Unstage All is left")
    shortcut("U", VK.SHIFT, expect=lambda: staged(repository) == [], description="Ctrl+Shift+U unstages everything")
    settled()
    command(ID.HIDE_UNTRACKED)
    wait(lambda: count() == 1, "untracked file hidden")
    settled()
    command(ID.STAGE_ALL)
    wait(lambda: staged(repository) == ["one.txt"], "Stage All leaves hidden untracked files alone")
    settled()
    command(ID.UNSTAGE_ALL)
    wait(lambda: staged(repository) == [], "Unstage All from the menu")
    settled()
    command(ID.HIDE_UNTRACKED)
    wait(lambda: count() == 2, "untracked file shown")
    settled()


def page_shortcuts():
    shortcut("2", expect=lambda: visible(ID.HISTORY_LIST) and count(ID.HISTORY_LIST) >= 2, description="Ctrl+2 opens All Commits")
    settled()
    shortcut("4", expect=lambda: visible(ID.REVISION_FILES) and count(ID.REVISION_FILES) == 1, description="Ctrl+4 opens Changes", focus=ID.HISTORY_LIST)
    shortcut("5", expect=lambda: visible(ID.REVISION_FILES) and count(ID.REVISION_FILES) == 2, description="Ctrl+5 opens File Tree", focus=ID.HISTORY_LIST)
    shortcut("3", expect=lambda: visible(ID.REVISION_SUMMARY), description="Ctrl+3 opens Commit", focus=ID.HISTORY_LIST)
    settled()
    shortcut("1", expect=lambda: visible(ID.CHANGES) and not visible(ID.HISTORY_LIST), description="Ctrl+1 opens Local Changes", focus=ID.HISTORY_LIST)
    settled()


def characters_typed_with_altgr_run_no_shortcut():
    message = control(ID.MESSAGE)
    send(main, 0x28, message, 1)
    with held(VK.CONTROL, VK.MENU):
        for code in "FOQRHS12":
            key(message, ord(code))
        key(message, VK.COMMA)
        time.sleep(0.6)
        assert u.GetFocus() == message, "AltGr+F stays in the commit message"
    assert app_process().poll() is None and not popup() and visible(ID.CHANGES)
    assert [name for hwnd, name in windows() if name and hwnd != main.handle] == [], windows()
    shortcut("F", expect=lambda: u.GetFocus() == control(ID.FILE_FILTER), description="Ctrl+F still moves to the search box", focus=ID.MESSAGE)


def body():
    first, second, third = [git_repository(fixture / name, {"one.txt": "one\n"}) for name in ["First", "Second", "Third"]]
    git_commit(first, "second", {"two.txt": "two\n"})
    write(first / "one.txt", "changed\n")
    write(first / "fresh.txt", "fresh\n")
    workspaces(("W", [first, second, third]))
    start_at(first)
    ready("First", 2)
    repository_shortcuts()
    staging_shortcuts(first)
    page_shortcuts()
    characters_typed_with_altgr_run_no_shortcut()
    write(first / "later.txt", "later\n")
    shortcut("R", expect=lambda: label(ID.LOCAL_PAGE) == "Local Changes (3)", description="Ctrl+R refreshes")
    settled()
    shortcut(VK.COMMA, expect=popup, description="Ctrl+comma opens the Settings menu")
    shot(popup(), "settings-menu.png")
    entries = menu_entries(popup())[2]
    assert {ID.DARK_SCHEME, ID.INTERFACE_FONT, ID.DIFF_FONT, ID.SINGLE_MESSAGE_BOX} < set(entries)
    assert entries[ID.SAVE_SETTINGS_AGAIN][1] == "Sa&ve settings again" and entries[ID.RECOVER_SETTINGS][1] == "Re&cover settings"
    assert not menu_enabled(ID.SAVE_SETTINGS_AGAIN) and not menu_enabled(ID.RECOVER_SETTINGS)
    dismiss_menu()
    key(main, VK.ESCAPE)
    send(main, 0x28, control(ID.CHANGES), 1)
    with held(VK.CONTROL):
        post(control(ID.CHANGES), 0x100, ord("Q"), 1)
        wait(lambda: app_process().poll() is not None, "Ctrl+Q quits")


test(body)
