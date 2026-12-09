from collections import Counter
from harness import *

u.GetSubMenu.argtypes = [w.HMENU, c.c_int]
u.GetSubMenu.restype = w.HMENU


def decode(value):
    return value.to_bytes(4, "little")[:3].hex()


def sample_image(image, x, y):
    _, width, height, _ = image
    return bytes(pixel(image, int(width * x), int(height * y))).hex()


def sample(hwnd, x, y):
    return sample_image(capture(hwnd), x, y)


def samples(hwnd):
    image = capture(hwnd)
    return Counter(sample_image(image, x / 11, y / 13) for x in range(1, 11) for y in range(1, 13))


def body():
    git_repository(git, {"a.txt": "one\n", "b.txt": "two\n"}, "Create the files")
    git_commit(git, "Keep the selected revision", {"a.txt": "one more\n", "b.txt": "two more\n"})
    write(git / "a.txt", "working\n")
    workspaces(("Development", [git]))
    start_at(git)
    settled()
    assert decode(send(control(ID.CHANGES), 0x1000, 0, 0)) == "0e1420"
    assert decode(send(control(ID.REFS), 0x1000, 0, 0)) == "171d2a"
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) >= 2 and count(ID.REVISION_FILES) == 2 and "Keep the selected revision" in label(ID.REVISION_SUMMARY), "history")
    assert decode(send(control(ID.REVISION_FILES), 0x1000, 0, 0)) == "202634"

    workspace_menu = u.GetSubMenu(u.GetMenu(main), 0)
    assert send(main, 0x120, ord("n") | (16 << 16), workspace_menu) == (2 << 16) | 2, "workspace mnemonic"
    post(main, 0x112, 0xF100, ord("w"))
    menu = wait(popup, "workspace popup")
    assert samples(menu)["040814"] > 25, samples(menu)
    shot(menu, "theme-menu.png")
    post(main, 0x100, ord("N"), 1)
    editor = dialog("New workspace")
    time.sleep(0.45)
    assert samples(editor)["171d2a"] > 12, samples(editor)
    assert samples(child(editor, 301))["252c39"] > 20, samples(child(editor, 301))
    assert sample(child(editor, 301), .5, 0) == "cda991"
    assert samples(child(editor, IDOK))["786058"] > 10, samples(child(editor, IDOK))
    shot(editor, "theme-dialog.png")
    answer(editor, IDCANCEL)

    command(ID.ACTIVITY_LOG)
    details = dialog("Activity")
    time.sleep(0.45)
    shot(details, "theme-activity.png")
    activity_colors = samples(details)
    assert activity_colors["252c39"] > 60 and activity_colors["171d2a"] > 4 and "ffffff" not in activity_colors, activity_colors
    post(details, 0x10, 0, 0)
    wait(lambda: not u.IsWindow(details), "close activity")

    command(ID.REMOVE_REPOSITORY)
    confirmation = wait(lambda: next((h for h, t in windows() if h != main.handle and t == "RepoMan" and child(h, IDNO)), None), "confirm removal")
    assert send(confirmation, 0x400, 0, 0) & 0xFFFF == IDNO, "No is the default"
    answer(confirmation, IDNO)
    assert label(ID.TITLE) == git.name


test(body)
