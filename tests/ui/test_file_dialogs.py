from harness import *

FOLDER_TEXT, BROWSE, CHECKOUT_PARENT, FOLDER_NAME_BOX = 301, 304, 309, 1152


def modern(box):
    return any(class_name(hwnd) == "DirectUIHWND" for hwnd in descendants(box))


def pick_folder(owner, caption, folder):
    post(owner, 0x111, BROWSE, 0)
    box = dialog(caption)
    wait(lambda: modern(box), "modern folder picker")
    shot(box, "file-dialog-folder.png")
    name = wait(lambda: next((hwnd for hwnd in descendants(box) if class_name(hwnd) == "Edit" and u.GetDlgCtrlID(hwnd) == FOLDER_NAME_BOX), None), "folder name box")
    time.sleep(0.3)
    set_text(name, str(folder))
    for attempt in range(3):
        post(box, 0x111, IDOK, 0)
        try:
            wait(lambda: not u.IsWindow(box), "close " + caption, 2)
            return
        except AssertionError:
            continue
    raise AssertionError("folder picker stayed open")


def body():
    git_repository(git, {"a.txt": "a\n"})
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)
    picked = fixture / "picked folder"
    picked.mkdir()

    command(ID.OPEN_REPOSITORY)
    box = dialog("Add local repository")
    pick_folder(box, "Choose a local Git repository or SVN working copy", picked)
    wait(lambda: text(child(box, FOLDER_TEXT)) == str(picked), "picked folder filled in")
    answer(box, IDCANCEL)

    wait(lambda: menu_enabled(ID.ADD_FROM_URL), "Add from URL enabled")
    command(ID.ADD_FROM_URL)
    box = dialog("Add from URL")
    pick_folder(box, "Choose the parent folder for the new working copy", picked)
    wait(lambda: text(child(box, CHECKOUT_PARENT)) == str(picked), "parent folder filled in")
    answer(box, IDCANCEL)


test(body)
