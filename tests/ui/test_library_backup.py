from harness import *

backup = profile / "workspaces.backup.json"
unreadable = profile / "workspaces.unreadable.json"


def restore_prompt():
    box = wait(lambda: next((hwnd for hwnd, caption in windows() if caption == "repoman" and hwnd != main.handle and child(hwnd, IDYES)), None), "restore prompt")
    text = wait(lambda: "\n".join(title(item) for item in descendants(box)), "prompt text")
    assert "Restore the backup saved" in text and "Development" in text and "Second" not in text, text
    return box


def body():
    repository = git_repository(fixture / "Alpha", {"a.txt": "a\n"})
    workspaces(("Development", [repository]))
    start_at(repository)
    command(ID.NEW_WORKSPACE)
    box = dialog("New workspace")
    set_text(child(box, 301), "Second")
    answer(box)
    wait(lambda: "Second" in library.read_text(encoding="utf-8"), "library saved with the new workspace")
    wait(lambda: backup.exists() and "Development" in backup.read_text(encoding="utf-8"), "previous library backed up")
    assert "Second" not in backup.read_text(encoding="utf-8")
    close()

    library.write_text("{", encoding="utf-8")
    launch()
    reported("Could not load workspace settings")
    answer(restore_prompt(), IDNO)
    assert library.read_text(encoding="utf-8") == "{" and not unreadable.exists(), "declining leaves the files alone"
    assert menu_enabled(ID.RECOVER_SETTINGS) and not menu_enabled(ID.SAVE_SETTINGS_AGAIN)

    command(ID.RECOVER_SETTINGS)
    answer(restore_prompt(), IDYES)
    ready("Alpha")
    assert unreadable.read_text(encoding="utf-8") == "{", "the unreadable library is kept"
    assert "Second" not in library.read_text(encoding="utf-8")
    close()


test(body)
