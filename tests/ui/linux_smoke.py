"""Run with xvfb-run -a dbus-run-session -- python3 tests/ui/linux_smoke.py PATH_TO_REPOMAN."""
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import time

import pyatspi
from gi.repository import GLib


def command(*args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def wait_for(predicate, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        try:
            result = predicate()
        except GLib.Error:
            # AT-SPI can retire a widget between listing and inspecting it.
            result = None
        if result:
            return result
        time.sleep(0.1)
    raise AssertionError("Timed out waiting for repoman")


def descendants(node):
    yield node
    for child in node:
        if child is not None:
            yield from descendants(child)


def find(name):
    return wait_for(lambda: next((node for node in descendants(app) if node.name == name), None))


def click(node):
    if node.getRole() == pyatspi.ROLE_PUSH_BUTTON and node.queryAction().nActions:
        assert node.queryAction().doAction(0)
        return
    bounds = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
    command("xdotool", "mousemove", str(bounds.x + bounds.width // 2),
            str(bounds.y + bounds.height // 2), "click", "1")


def right_click(node):
    bounds = node.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
    command("xdotool", "mousemove", str(bounds.x + min(12, bounds.width // 2)),
            str(bounds.y + bounds.height // 2), "click", "3")


def right_click_diff_line(marker):
    view = wait_for(lambda: next((node for node in descendants(app)
                                 if node.getRole() == pyatspi.ROLE_TEXT and node.getState().contains(pyatspi.STATE_SHOWING)
                                 and marker in node.queryText().getText(0, -1)), None))
    text = view.queryText()
    content = text.getText(0, -1)
    offset = content.index(marker)
    try:
        x, y, _, height = text.getCharacterExtents(offset, pyatspi.WINDOW_COORDS)
        point = x + 2, y + height // 2
    except GLib.Error:
        # Ubuntu 24.04 GTK can expose the text but reject GetCharacterExtents.
        # Both fixtures start at the top of an unscrolled, default-font diff.
        bounds = view.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        line = content.count("\n", 0, offset)
        point = bounds.x + 12, bounds.y + 13 + line * 16
    command("xdotool", "mousemove", str(point[0]), str(point[1]), "click", "3")


def menu_option(name, index):
    # GTK exposes these popover items without accessible names.
    button = find(name)
    click(next(node for node in descendants(button) if node.getRole() == pyatspi.ROLE_TOGGLE_BUTTON))

    def activate_item():
        items = [node for node in descendants(button) if node.getRole() == pyatspi.ROLE_MENU_ITEM]
        if len(items) > index:
            state = items[index].getState()
            if state.contains(pyatspi.STATE_SHOWING) and state.contains(pyatspi.STATE_SENSITIVE):
                return items[index].queryAction().doAction(0)

    wait_for(activate_item)


def main_window():
    return wait_for(lambda: next((window for window in app if window is not None and window.name == "repoman"), None))


def focus_main_window():
    if main_window().getState().contains(pyatspi.STATE_ACTIVE):
        return
    window = command("xdotool", "search", "--onlyvisible", "--pid", str(process.pid),
                     "--name", "^repoman$").splitlines()[0]
    command("xdotool", "windowfocus", "--sync", window)
    wait_for(lambda: main_window().getState().contains(pyatspi.STATE_ACTIVE))


def return_to_clone():
    # Xvfb has no window manager to restore focus. Activation can start a refresh.
    focus_main_window()
    wait_for(lambda: any("Ready  ·  clone" in node.name for node in descendants(app)))


def shortcut(keys):
    focus_main_window()
    command("xdotool", "key", "--clearmodifiers", keys)


def repository_dialog():
    return next((window for window in app if window is not None and window.name == "Open repository"), None)


def open_repository_dialog():
    click(find("Open repository"))
    dialog = wait_for(repository_dialog)
    window = command("xdotool", "search", "--onlyvisible", "--name", "^Open repository$")
    command("xdotool", "windowfocus", window)
    return dialog


def activity_report():
    dialog = find("Activity")
    view = next(node for node in descendants(dialog) if node.getRole() == pyatspi.ROLE_TEXT)
    assert not view.getState().contains(pyatspi.STATE_EDITABLE)
    return view.queryText().getText(0, -1)


def open_menu_items():
    return [node.getIndexInParent() for node in descendants(app)
            if node.getRole() == pyatspi.ROLE_MENU_ITEM and not node.name and node.getState().contains(pyatspi.STATE_SHOWING)]


def press_until(keys, reached):
    for attempt in range(4):
        command("xdotool", "key", "--clearmodifiers", keys)
        try:
            return wait_for(reached, 4)
        except AssertionError:
            continue
    raise AssertionError(f"{keys} had no effect")


def open_menu(group):
    focus_main_window()
    press_until("alt+" + group, open_menu_items)


def menu(group, *keys):
    open_menu(group)
    for key in keys[:-1]:
        parent_items = open_menu_items()
        press_until(key, lambda: open_menu_items() != parent_items)
    press_until(keys[-1], lambda: not open_menu_items())


def settled(name):
    def ready():
        time.sleep(0.1)
        return any(f"Ready  ·  {name}" in node.name for node in descendants(app))
    wait_for(lambda: all(ready() for _ in range(5)))


def showing(predicate):
    return wait_for(lambda: next((node for node in descendants(app)
                                 if predicate(node.name) and node.getState().contains(pyatspi.STATE_SHOWING)), None))


def reference_label(group, name):
    def locate():
        section = next((node for node in descendants(app) if node.getRole() == pyatspi.ROLE_PUSH_BUTTON
                        and node.name.split(" ", 1)[0] == group and node.getState().contains(pyatspi.STATE_SHOWING)), None)
        if section:
            labels = [node for node in descendants(section) if node.getRole() == pyatspi.ROLE_LABEL
                      and node.name.lstrip("▸▾ ") == name]
            assert len(labels) <= 1, f"Duplicate {group} row for {name}"
            if labels:
                return labels[0]
    return wait_for(locate)


def check_ignore_whitespace(repository):
    def shows(text):
        return wait_for(lambda: any(text in node.queryText().getText(0, -1)
                                    for node in descendants(app) if node.getRoleName() == "text"))

    (repository / "example.txt").write_text("  initial\n")
    shortcut("F5")
    shows("+  initial")
    menu_option("File list", 9)  # Ignore Whitespace in Diffs
    shows("No differences apart from whitespace.")
    find("example.txt  ·  Whitespace ignored")
    menu_option("File list", 9)  # Ignore Whitespace in Diffs
    shows("+  initial")
    (repository / "example.txt").write_text("initial words\n")
    shortcut("F5")
    shows("+initial words")
    diff = next(node.queryText() for node in descendants(app)
                if node.getRoleName() == "text" and "+initial words" in node.queryText().getText(0, -1))
    added = diff.getText(0, -1).index("+initial words")
    assert "bg-color" in diff.getAttributes(added + len("+initial w"))[0], diff.getAttributes(added + len("+initial w"))
    assert "bg-color" not in diff.getAttributes(added + 1)[0], diff.getAttributes(added + 1)
    (repository / "example.txt").write_text("changed\n")
    shortcut("F5")
    shows("+changed")
    find("Ready  ·  git-demo")


def check_branch_cleanup():
    command("git", "branch", "stale", cwd=git)
    click(find("Refresh"))
    find("Ready  ·  git-demo")
    right_click(wait_for(lambda: next((node for node in descendants(app)
                                      if node.getRole() == pyatspi.ROLE_LABEL and node.name == "Branches"), None)))
    find("New Branch…")
    find("Push Branches…")
    click(find("Clean Up Branches…"))
    dialog = find("Clean up branches")
    stale = showing(lambda name: name == "stale  (merged)")
    assert stale.getState().contains(pyatspi.STATE_CHECKED)
    feature = showing(lambda name: name == "feature  (merged)")
    click(feature)
    wait_for(lambda: not feature.getState().contains(pyatspi.STATE_CHECKED))
    click(next(node for node in descendants(dialog) if node.name == "Delete"))
    wait_for(lambda: "stale" not in command("git", "branch", "--format=%(refname:short)", cwd=git).split())
    assert "feature" in command("git", "branch", "--format=%(refname:short)", cwd=git).split()
    wait_for(lambda: not any(window and window.name == "Clean up branches" for window in app))
    find("Ready  ·  git-demo")


def check_repository_info():
    titles = wait_for(lambda: [node for node in descendants(app) if node.name == "git-demo" and node.getRole() == pyatspi.ROLE_LABEL
                               and node.getState().contains(pyatspi.STATE_SHOWING)])
    title = max(titles, key=lambda node: node.queryComponent().getExtents(pyatspi.WINDOW_COORDS).y)
    def open_menu():
        right_click(title)
        return any(node.name == "Show in File Manager" for node in descendants(app))
    wait_for(open_menu)
    find("Copy Full Path")
    find("Edit Remote URL…")
    click(find("Open in Terminal"))
    wait_for(lambda: terminal_report.exists() and terminal_report.read_text() == f"{git}\n")
    find("Ready  ·  git-demo")
    right_click(title)
    click(find("Repository Info…"))
    dialog = wait_for(lambda: next((window for window in app if window is not None and window.name == "Repository info · git-demo"), None))
    view = wait_for(lambda: next((node for node in descendants(dialog) if node.getRole() == pyatspi.ROLE_TEXT), None))
    report = wait_for(lambda: view.queryText().getText(0, view.queryText().characterCount))
    assert not view.getState().contains(pyatspi.STATE_EDITABLE)
    assert "Type: Git" in report.splitlines() and f"Path: {git}" in report.splitlines(), report
    click(next(node for node in descendants(dialog) if node.name == "Copy all" and node.getRole() == pyatspi.ROLE_PUSH_BUTTON))
    click(next(node for node in descendants(dialog) if node.name == "Close" and node.getRole() == pyatspi.ROLE_PUSH_BUTTON))
    wait_for(lambda: not any(window is not None and window.name == "Repository info · git-demo" for window in app))
    find("Ready  ·  git-demo")


def edit_form(title, *values):
    dialog = wait_for(lambda: next((window for window in app if window is not None and window.name == title), None))
    fields = wait_for(lambda: editors(dialog))
    before = [field.queryText().getText(0, field.queryText().characterCount) for field in fields]
    for field, value in zip(fields, values):
        field.queryEditableText().setTextContents(value)
    click(next(node for node in descendants(dialog) if node.name == "Save" and node.getRole() == pyatspi.ROLE_PUSH_BUTTON))
    wait_for(lambda: not any(window is not None and window.name == title for window in app))
    return before


def edit_repository_url(name, entry, title, *values):
    titles = wait_for(lambda: [node for node in descendants(app) if node.name == name and node.getRole() == pyatspi.ROLE_LABEL
                               and node.getState().contains(pyatspi.STATE_SHOWING)])
    right_click(max(titles, key=lambda node: node.queryComponent().getExtents(pyatspi.WINDOW_COORDS).y))
    click(find(entry))
    before = edit_form(title, *values)
    find(f"Ready  ·  {name}")
    return before


def check_svn_url():
    original, moved = (root / "server").as_uri(), root / "moved-server"
    shutil.copytree(root / "server", moved)
    current = lambda: command("svn", "info", "--show-item", "url", cwd=svn)
    for target in (moved.as_uri(), original):
        before = current()
        assert edit_repository_url("svn-demo", "Edit Repository URL…", "Edit repository URL", target) == [before]
        wait_for(lambda: current() == target)
        find("Ready  ·  svn-demo")


def check_clone_url(clone):
    original, moved = command("git", "remote", "get-url", "origin", cwd=clone), str(root / "elsewhere.git")
    current = lambda *kind: command("git", "remote", "get-url", *kind, "origin", cwd=clone)
    assert edit_repository_url("clone", "Edit Remote URL…", "Edit remote URL", moved) == [original]
    wait_for(lambda: current() == moved)
    command("git", "remote", "set-url", "--push", "origin", str(root / "push-only.git"), cwd=clone)
    assert edit_repository_url("clone", "Edit Remote URL…", "Edit remote URL", original, "") == [moved, str(root / "push-only.git")]
    wait_for(lambda: current("--push") == original)


def check_submodule_editing(parent, module):
    def submodule_menu():
        right_click(reference_label("Submodules", "common"))
    source = root / "submodule-source"
    command("git", "clone", "-q", git, source)
    command("git", "switch", "-q", "-c", "followed", cwd=source)
    command("git", "-c", "user.name=Test", "-c", "user.email=test@example.org", "commit", "-q", "--allow-empty", "-m", "Followed", cwd=source)
    setting = lambda name: command("git", "config", "--file", ".gitmodules", "--default", "", "--get", f"submodule.common.{name}", cwd=parent)
    submodule_menu()
    find("Update to Latest Commit")
    click(find("Edit URL and Branch…"))
    assert edit_form("Edit submodule", str(source), "followed") == [str(git), ""]
    wait_for(lambda: (setting("url"), setting("branch")) == (str(source), "followed"))
    wait_for(lambda: command("git", "remote", "get-url", "origin", cwd=module) == str(source))
    settled("parent")
    submodule_menu()
    click(find("Update to Latest Commit of followed"))
    wait_for(lambda: command("git", "log", "-1", "--format=%s", cwd=module) == "Followed")
    settled("parent")
    command("git", "add", "common", ".gitmodules", cwd=parent)
    shortcut("F5")
    settled("parent")


def check_submodules_follow_branches(parent, module):
    def switch(name):
        branch = reference_label("Branches", name)
        bounds = branch.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        command("xdotool", "mousemove", str(bounds.x + 30), str(bounds.y + 8), "click", "3")
        click(find(f"Switch to {name}"))
        wait_for(lambda: command("git", "branch", "--show-current", cwd=parent) == name)
        settled("parent")
    author = ("-c", "user.name=Test", "-c", "user.email=test@example.org")
    version = lambda: command("git", "rev-parse", "HEAD", cwd=module)
    old = version()
    command("git", "switch", "-q", "-c", "stays", cwd=parent)
    command("git", *author, "commit", "-q", "-m", "Submodule", cwd=parent)
    command("git", "switch", "-q", "-c", "moves", cwd=parent)
    command("git", *author, "commit", "-q", "--allow-empty", "-m", "Next", cwd=root / "submodule-source")
    new = command("git", "rev-parse", "HEAD", cwd=root / "submodule-source")
    command("git", "update-index", "--cacheinfo", f"160000,{new},common", cwd=parent)
    command("git", *author, "commit", "-q", "-m", "Next submodule", cwd=parent)
    command("git", "switch", "-q", "stays", cwd=parent)
    shortcut("F5")
    settled("parent")
    switch("moves")
    wait_for(lambda: version() == new)
    showing(lambda name: name == "Switched to moves. Updated common.")
    find("Local changes  (0)")
    switch("stays")
    wait_for(lambda: version() == old)
    command("git", *author, "commit", "-q", "--allow-empty", "-m", "Own work", cwd=module)
    own = version()
    switch("moves")
    showing(lambda name: "Didn't update common" in name)
    assert version() == own
    command("git", "checkout", "-q", new, cwd=module)
    shortcut("F5")
    settled("parent")


def check_file_restore():
    for label, content in [("Restore Version from ", "initial\n"), ("Restore This Version", "changed\n")]:
        right_click(showing(lambda name: name.endswith("example.txt")))
        click(showing(lambda name: name.startswith(label)))
        click(find("Continue"))
        find("Ready  ·  git-demo")
        assert (git / "example.txt").read_text() == content
    click_history_row("Initial commit")
    wait_for(lambda: "Initial commit" in selected_history_subjects())
    right_click(showing(lambda name: name.endswith("example.txt")))
    click(showing(lambda name: name == "File History"))
    wait_for(lambda: "Initial commit" in selected_history_subjects()
             and not any(node.name == "First checkpoint" and node.getState().contains(pyatspi.STATE_SHOWING)
                         for node in descendants(app)))
    history_row("Updated example")
    click(find("All commits"))
    click_history_row("Updated example")
    wait_for(lambda: "Updated example" in selected_history_subjects())


def check_image_diff():
    def bitmap(color):
        return struct.pack("<2sIHHIIIIHHIIIIII", b"BM", 58, 0, 0, 54, 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0) + bytes(color)
    (svn / "picture.bmp").write_bytes(bitmap([0, 0, 255, 0]))
    command("svn", "add", "-q", "picture.bmp", cwd=svn)
    command("svn", "commit", "-q", "-m", "Picture", cwd=svn)
    (svn / "picture.bmp").write_bytes(bitmap([255, 0, 0, 0]))
    click(find("Refresh"))
    click(showing(lambda name: name.endswith("picture.bmp")))
    showing(lambda name: name == "BMP image 1 × 1  (58 bytes)\nBMP image 1 × 1  (58 bytes)")
    command("svn", "revert", "-q", "picture.bmp", cwd=svn)
    click(find("Refresh"))
    find("Ready  ·  svn-demo")


def list_item_of(node):
    while node is not None and node.getRoleName() != "list item":
        node = node.parent
    return node


def history_row(subject):
    return wait_for(lambda: next((node for node in descendants(app) if node.name == subject
                                  and node.getState().contains(pyatspi.STATE_SHOWING) and list_item_of(node) is not None), None))


def click_history_row(subject):
    wait_for(lambda: click(history_row(subject)) or True)


def selected_history_subjects():
    return [node.name for node in descendants(app) if node.getRoleName() == "label"
            and (item := list_item_of(node)) is not None and item.getState().contains(pyatspi.STATE_SELECTED)]


def push_button(name):
    return wait_for(lambda: next((node for node in descendants(app) if node.name == name
                                  and node.getRole() == pyatspi.ROLE_PUSH_BUTTON
                                  and node.getState().contains(pyatspi.STATE_SHOWING)), None))


def clean_from_local_changes(repository, kind, junk):
    junk.parent.mkdir(parents=True, exist_ok=True)
    junk.write_text("junk\n")
    click(find("Refresh"))
    find("Ready  ·  " + repository.name)
    right_click(showing(lambda name: name.startswith("Local changes")))
    showing(lambda name: name == "Reset All Changes…")
    click(showing(lambda name: name == f"Clean {kind} Files…"))
    message = wait_for(lambda: next((node for node in descendants(app) if node.name.startswith(f"Move the {kind.lower()} files")), None))
    assert junk.relative_to(repository).parts[0] in message.name, message.name
    click(push_button(f"Clean {kind.lower()} files"))
    wait_for(lambda: not junk.parent.exists())
    find("Ready  ·  " + repository.name)


def check_publish_branch(clone):
    command("git", "switch", "-q", "-c", "feature/publish", cwd=clone)
    shortcut("F5")
    find("Ready  ·  clone")
    click(find("Push"))
    dialog = wait_for(lambda: next((window for window in app if window is not None and window.name == "Push"), None))
    branch = wait_for(lambda: next((node for node in editors(dialog) if node.queryText().getText(0, node.queryText().characterCount) == "feature/publish"), None))
    branch.queryEditableText().setTextContents("feature/linux-published")
    click(next(node for node in descendants(dialog) if node.name == "Push" and node.getRole() == pyatspi.ROLE_PUSH_BUTTON))
    destination = Path(command("git", "remote", "get-url", "--push", "origin", cwd=clone))
    wait_for(lambda: (destination / "refs/heads/feature/linux-published").exists())
    wait_for(lambda: subprocess.run(["git", "config", "branch.feature/publish.merge"], cwd=clone, capture_output=True, text=True)
             .stdout.strip() == "refs/heads/feature/linux-published")
    command("git", "switch", "-q", "-", cwd=clone)
    shortcut("F5")
    find("Ready  ·  clone")


def dialog_named(name):
    return wait_for(lambda: next((window for window in app if window is not None and window.name == name), None))


def check_force_push_and_remote_delete(clone):
    destination = Path(command("git", "remote", "get-url", "--push", "origin", cwd=clone))
    start = command("git", "branch", "--show-current", cwd=clone)
    command("git", "switch", "-q", "-c", "reworded", cwd=clone)
    command("git", "commit", "-q", "--allow-empty", "-m", "Before", cwd=clone)
    command("git", "push", "-q", "-u", "origin", "reworded", cwd=clone)
    command("git", "commit", "-q", "--allow-empty", "--amend", "-m", "After", cwd=clone)
    shortcut("F5")
    showing(lambda name: name == "↓1 ↑1")
    find("Ready  ·  clone")
    click(find("Push"))
    dialog = dialog_named("Push")
    force = wait_for(lambda: next((node for node in descendants(dialog) if node.getRole() == pyatspi.ROLE_CHECK_BOX and "orce push" in node.name), None))
    assert not force.getState().contains(pyatspi.STATE_CHECKED)
    click(force)
    wait_for(lambda: force.getState().contains(pyatspi.STATE_CHECKED))
    click(next(node for node in descendants(dialog) if node.name == "Push" and node.getRole() == pyatspi.ROLE_PUSH_BUTTON))
    wait_for(lambda: command("git", "log", "-1", "--format=%s", "reworded", cwd=destination) == "After")
    find("Ready  ·  clone")
    command("git", "switch", "-q", start, cwd=clone)
    command("git", "branch", "-q", "-D", "reworded", cwd=clone)
    shortcut("F5")
    find("Ready  ·  clone")
    origin = reference_label("Remotes", "origin")
    origin_x = origin.queryComponent().getExtents(pyatspi.WINDOW_COORDS).x
    click(origin)
    branch = reference_label("Remotes", "reworded")
    assert branch.queryComponent().getExtents(pyatspi.WINDOW_COORDS).x == origin_x + 14
    right_click(branch)
    click(find("Delete origin/reworded…"))
    click(find("Continue"))
    wait_for(lambda: not command("git", "for-each-ref", "refs/heads/reworded", cwd=destination))
    find("Ready  ·  clone")
    click(reference_label("Remotes", "origin"))


def check_detached_new_branch(clone):
    branch = command("git", "branch", "--show-current", cwd=clone)
    command("git", "switch", "-q", "--detach", cwd=clone)
    shortcut("F5")
    find("Ready  ·  clone")
    click(find("New Branch"))
    dialog = wait_for(lambda: next((window for window in app if window is not None and window.name == "New branch"), None))
    editors(dialog)[0].queryEditableText().setTextContents("from-detached")
    click(next(node for node in descendants(dialog) if node.name == "Create" and node.getRole() == pyatspi.ROLE_PUSH_BUTTON))
    wait_for(lambda: subprocess.run(["git", "rev-parse", "-q", "--verify", "from-detached"], cwd=clone, capture_output=True, text=True)
             .stdout.strip() == command("git", "rev-parse", "HEAD", cwd=clone))
    find("Ready  ·  clone")
    command("git", "switch", "-q", branch, cwd=clone)
    command("git", "branch", "-q", "-D", "from-detached", cwd=clone)
    shortcut("F5")
    find("Ready  ·  clone")


def check_local_changes_menu():
    (svn / "sample.txt").write_text("edited\n")
    clean_from_local_changes(svn, "Unversioned", svn / "loose" / "junk.txt")
    menu("r", "e")
    click(push_button("Reset all changes"))
    wait_for(lambda: (svn / "sample.txt").read_text() == "sample\n")
    find("Ready  ·  svn-demo")


def check_current_commit():
    head = command("git", "log", "-1", "--format=%s", cwd=git)
    branch = command("git", "branch", "--show-current", cwd=git)
    click(find("All commits"))
    click_history_row("Rebase first")
    wait_for(lambda: "Rebase first" in selected_history_subjects())
    click(find("Jump to HEAD"))
    wait_for(lambda: head in selected_history_subjects())
    showing(lambda name: name == branch or name.startswith(branch + "  "))
    click_history_row("Rebase first")
    wait_for(lambda: head not in selected_history_subjects())
    shortcut("ctrl+h")
    wait_for(lambda: head in selected_history_subjects())


def check_rebase():
    def git_command(*args):
        return command("git", "-c", "user.name=Smoke", "-c", "user.email=smoke@example.invalid", *args, cwd=git)

    def subjects():
        return git_command("log", "--format=%s", "-4").splitlines()

    def button_in(dialog, name):
        return next(node for node in descendants(dialog) if node.name == name and node.getRole() == pyatspi.ROLE_PUSH_BUTTON)

    original = git_command("branch", "--show-current")
    git_command("switch", "-q", "-c", "rebase-base")
    (git / "base.txt").write_text("base\n")
    git_command("add", "base.txt")
    git_command("commit", "-qm", "Base extra")
    git_command("switch", "-q", "-c", "rebase-demo", original)
    for name in ("one", "two"):
        (git / f"rebase-{name}.txt").write_text(name + "\n")
        git_command("add", f"rebase-{name}.txt")
        git_command("commit", "-qm", f"Rebase {name}")
    click(find("Refresh"))
    find("Ready  ·  git-demo")
    right_click(reference_label("Branches", "rebase-base"))
    click(find("Rebase 'rebase-demo' onto rebase-base…"))
    click(button_in(find("Rebase"), "Rebase"))
    wait_for(lambda: subjects()[:3] == ["Rebase two", "Rebase one", "Base extra"])
    find("Ready  ·  git-demo")
    click(find("All commits"))
    click_history_row("Rebase one")
    right_click(history_row("Rebase one"))
    click(find("Interactive Rebase 'rebase-demo' from Here…"))
    dialog = find("Interactive rebase")
    click(showing(lambda name: name.startswith("Pick") and name.endswith("Rebase two")))
    command("xdotool", "key", "d")
    showing(lambda name: name.startswith("Drop") and name.endswith("Rebase two"))
    click(showing(lambda name: name.startswith("Pick") and name.endswith("Rebase one")))
    command("xdotool", "key", "r")
    message = wait_for(lambda: next((node for node in descendants(dialog) if node.name == "Message"
                                    and node.getState().contains(pyatspi.STATE_EDITABLE)
                                    and node.getState().contains(pyatspi.STATE_SENSITIVE)), None))
    message.queryEditableText().setTextContents("Rebase first")
    click(button_in(dialog, "Rebase"))
    wait_for(lambda: subjects()[:2] == ["Rebase first", "Base extra"])
    assert not (git / "rebase-two.txt").exists()
    find("Ready  ·  git-demo")
    git_command("switch", "-q", original)
    click(find("Refresh"))
    find("Ready  ·  git-demo")


def editors(widget):
    return [node for node in descendants(widget) if node.getState().contains(pyatspi.STATE_EDITABLE)]


def check_commit_selection():
    row = find("Updated example")
    while row.getRoleName() != "list item":
        row = row.parent
    commits = row.parent
    selection = commits.querySelection()

    def select(index, expected, *modifiers):
        for key in modifiers:
            command("xdotool", "keydown", key)
        try:
            click(commits[index])
        finally:
            for key in reversed(modifiers):
                command("xdotool", "keyup", key)
        selected = {i for i in range(commits.childCount) if selection.isChildSelected(i)}
        assert selected == expected, (index, modifiers, selected, expected)

    select(1, {1})
    select(0, {0})
    select(2, {0, 2}, "Control_L")
    select(2, {0}, "Control_L")
    select(1, {1})
    select(3, {1, 2, 3}, "Shift_L")
    select(0, {0})
    select(2, {0, 2}, "Control_L")
    select(3, {0, 2, 3}, "Control_L", "Shift_L")
    select(0, {0})
    select(1, {0, 1}, "Control_L")
    right_click(commits[0])
    find("Copy 2 SHAs")
    find("Cherry-pick 2 Commits…")
    command("xdotool", "key", "Escape")
    select(0, {0})


def starred_tabs():
    tabs = [node for node in descendants(app)
            if node.getRole() == pyatspi.ROLE_PUSH_BUTTON and node.description == "Has local changes"]
    texts = [[label.name for label in descendants(tab)
              if label.name and label.getState().contains(pyatspi.STATE_SHOWING)] for tab in tabs]
    assert all(text[-1] == "*" for text in texts), texts
    return [text[-2] for text in texts]


def check_settings_menu():
    config = root / "config/repoman"

    def choose(key):
        focus_main_window()
        press_until("ctrl+comma", open_menu_items)
        press_until(key, lambda: not open_menu_items())

    def scheme():
        return json.loads((config / "workspaces.json").read_text()).get("appearance", {}).get("scheme", "Dark")

    config.chmod(0o500)
    choose("l")
    wait_for(lambda: next((node for node in descendants(app) if node.name.startswith(
        "Workspace settings are unsaved. Choose Settings > Save settings again.")), None))
    assert scheme() == "Dark"
    config.chmod(0o700)
    menu("t", "v")
    wait_for(lambda: scheme() == "Light")
    settled("git-demo")
    choose("d")
    wait_for(lambda: scheme() == "Dark")
    settled("git-demo")


def check_unselected_file_row():
    click(find("sub/one"))
    command("xdotool", "mousemove", "0", "0")
    bounds = find("sub/two").queryComponent().getExtents(pyatspi.WINDOW_COORDS)
    point = f"{os.environ['DISPLAY']}+{bounds.x + bounds.width // 2},{bounds.y + bounds.height // 2}"
    background = subprocess.check_output([
        "ffmpeg", "-nostdin", "-loglevel", "error", "-f", "x11grab", "-video_size", "1x1", "-draw_mouse", "0",
        "-i", point, "-frames:v", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-",
    ])
    assert background.hex() == "0e1420", f"Unselected file row background: {background.hex()}"


def check_menus():
    def settings():
        return json.loads((root / "config/repoman/workspaces.json").read_text())

    def draft():
        return editors(find("Commit staged").parent)

    def draft_text():
        return [node.queryText().getText(0, node.queryText().characterCount) for node in draft()]

    assert [node.name for node in descendants(app) if node.getRole() == pyatspi.ROLE_MENU_ITEM][:4] == [
        "Workspace", "Repository", "SSH keys", "Settings"]
    menu("w", "n")
    editors(find("New workspace"))[0].queryEditableText().setTextContents("Trial")
    click(find("Create"))
    find("Ready  ·  Trial")
    menu("w", "r")
    editors(find("Rename workspace"))[0].queryEditableText().setTextContents("Renamed")
    click(find("Rename"))
    find("Ready  ·  Renamed")
    menu("w", "a")
    url, parent, folder, depth = editors(find("Add from URL"))
    first_parent_text = parent.queryText().getText(0, parent.queryText().characterCount)
    url.queryEditableText().setTextContents(git.as_uri())
    wait_for(lambda: folder.queryText().getText(0, folder.queryText().characterCount) == git.name)
    folder.queryEditableText().setTextContents("shallow")
    depth.queryEditableText().setTextContents("1")
    click(find("Clone"))
    find("Ready  ·  shallow")
    assert command("git", "rev-parse", "--is-shallow-repository", cwd=root / "shallow") == "true"
    assert command("git", "rev-list", "--count", "HEAD", cwd=root / "shallow") == "1"
    menu("r", "r")
    click(find("Remove"))
    find("Ready  ·  Renamed")
    menu("w", "a")
    url, parent, folder, depth = editors(find("Add from URL"))
    assert [editor.queryText().getText(0, editor.queryText().characterCount)
            for editor in (url, parent, folder, depth)] == ["", first_parent_text, "", "1"]
    depth.queryEditableText().setTextContents("")
    url.queryEditableText().setTextContents(git.as_uri())
    wait_for(lambda: folder.queryText().getText(0, folder.queryText().characterCount) == git.name)
    folder.queryEditableText().setTextContents("clone")
    click(find("Clone"))
    clone = root / "clone"
    find("Ready  ·  clone")
    click(find("Pull"))
    pull = wait_for(lambda: next((window for window in app if window and window.name == "Pull"), None))
    confirm = wait_for(lambda: next((node for node in descendants(pull)
                                     if node.name == "Pull" and node.getRole() == pyatspi.ROLE_PUSH_BUTTON), None))
    click(confirm)
    wait_for(lambda: all(window is None or window.name != "Pull" for window in app))
    find("Ready  ·  clone")
    branch = reference_label("Branches", command("git", "branch", "--show-current", cwd=clone))
    origin = reference_label("Remotes", "origin")
    assert origin.queryComponent().getExtents(pyatspi.WINDOW_COORDS).x == branch.queryComponent().getExtents(pyatspi.WINDOW_COORDS).x
    for target, actions in [
        ("Remotes", ["Add Remote…"]),
        ("origin", ["Fetch origin", "Prune origin", "Edit URL of origin…", "Rename origin…", "Remove origin…", "Copy Remote URL"]),
        ("Submodules", ["Add Submodule…", "Update All Submodules"]),
        ("Worktrees", ["New Worktree…", "Prune Worktrees"]),
        ("Stashes", ["Stash Changes…"]),
    ]:
        heading = wait_for(lambda: next((node for node in descendants(app)
                                         if node.getRole() == pyatspi.ROLE_LABEL and node.name == target), None))
        right_click(heading)
        for action in actions:
            find(action)
        command("xdotool", "key", "Escape")
    check_clone_url(clone)
    click(find("New Branch"))
    find("New branch")
    click(find("Cancel"))
    click(find("Reflog"))
    wait_for(lambda: any(node.name.startswith("clone: from ") for node in descendants(app)))
    click(wait_for(lambda: next((node for node in descendants(app) if node.name.startswith("Local changes")), None)))
    check_conflict(clone)
    return_to_clone()
    (clone / "sub").mkdir()
    for filename in ("one", "two"):
        (clone / "sub" / filename).write_text("new")
    shortcut("F5")
    find("Unstaged  (2)")
    find("Ready  ·  clone")
    check_unselected_file_row()
    shortcut("ctrl+f")
    command("xdotool", "type", "one")
    find("Unstaged  (1 of 2)")
    command("xdotool", "key", "Return")
    wait_for(lambda: settings().get("searches", {}).get("files", [{}])[0].get("text") == "one")
    command("xdotool", "key", "Escape")
    find("Unstaged  (2)")
    command("xdotool", "key", "Down")
    wait_for(lambda: any(node.name == "one" and node.getRole() == pyatspi.ROLE_PUSH_BUTTON
                         and node.getState().contains(pyatspi.STATE_SHOWING) for node in descendants(app)))
    command("xdotool", "key", "Return")
    find("Unstaged  (1 of 2)")
    shortcut("ctrl+f")
    command("xdotool", "key", "Escape")
    find("Unstaged  (2)")
    find("Ready  ·  clone")
    menu_option("File list", 0)  # View as Tree
    find("sub")
    find("one")
    find("Ready  ·  clone")
    right_click(find("one"))
    find("Ignore one")
    find("Ignore Folder sub/")
    delete = find("Delete…")
    while delete.getRole() != pyatspi.ROLE_PUSH_BUTTON:
        delete = delete.parent
    click(delete)
    find("Delete files")
    click(find("Cancel"))
    wait_for(lambda: all(window is None or window.getRole() not in (pyatspi.ROLE_DIALOG, pyatspi.ROLE_ALERT) for window in app))
    return_to_clone()
    assert (clone / "sub/one").exists()
    shortcut("ctrl+a")
    click(find("Stage"))
    find("Staged  (2)")
    assert command("git", "diff", "--cached", "--name-only", cwd=clone).splitlines() == ["sub/one", "sub/two"]
    find("Ready  ·  clone")
    menu_option("File list", 1)  # View as List
    wait_for(lambda: not settings().get("file_list", {}).get("tree"))
    find("Ready  ·  clone")
    multiline = "Fix\nOne\nTwo\nThree"
    subject, description = draft()
    description.queryEditableText().setTextContents(multiline)
    click(description)
    shortcut("ctrl+a")
    shortcut("ctrl+c")
    description.queryEditableText().setTextContents("Notes")
    click(subject)
    shortcut("ctrl+v")
    wait_for(lambda: draft_text() == ["Fix", "Notes\nOne\nTwo\nThree"])
    menu("t", "s")
    wait_for(lambda: len(draft()) == 1)
    click(draft()[0])
    shortcut("ctrl+a")
    shortcut("ctrl+v")
    wait_for(lambda: draft_text() == [multiline])
    menu("t", "s")
    wait_for(lambda: draft_text() == ["Fix", "One\nTwo\nThree"])
    draft()[0].queryEditableText().setTextContents("Subject")
    draft()[1].queryEditableText().setTextContents("Body")
    menu("t", "s")
    wait_for(lambda: draft_text() == ["Subject\n\nBody"])
    menu("t", "s")
    wait_for(lambda: draft_text() == ["Subject", "Body"])
    click(find("Amend"))
    find("Amend last commit")
    find("Ready  ·  clone")
    click(find("Amend"))
    wait_for(lambda: draft_text() == ["Subject", "Body"])
    click(find("Push after commit"))
    wait_for(lambda: settings().get("commit", {}).get("push_after_commit"))
    click(find("Push after commit"))
    wait_for(lambda: not settings().get("commit", {}).get("push_after_commit"))
    destination = root / "push.git"
    command("git", "init", "--bare", "-q", destination)
    command("git", "remote", "set-url", "--push", "origin", str(destination), cwd=clone)
    click(find("Commit and Push"))
    branch = command("git", "branch", "--show-current", cwd=clone)
    wait_for(lambda: (destination / "refs/heads" / branch).exists())
    assert command("git", "log", "-1", "--format=%s", branch, cwd=destination) == "Subject"
    find("Ready  ·  clone")
    check_publish_branch(clone)
    check_detached_new_branch(clone)
    check_force_push_and_remote_delete(clone)
    command("git", "bisect", "start", "HEAD", "HEAD~3", cwd=clone)
    shortcut("F5")
    click(find("Reset"))
    wait_for(lambda: not (clone / ".git/BISECT_START").exists())
    find("Ready  ·  clone")
    menu("s", "g")
    keys_dialog = find("Global SSH keys")
    editors(keys_dialog)[0].queryEditableText().setTextContents(str(root / "missing-key"))
    click(find("Save"))
    wait_for(lambda: any("Choose an existing SSH key file" in node.name for node in descendants(app)))
    click(find("Cancel"))
    wait_for(lambda: all(window is None or window.name != "Global SSH keys" for window in app))
    return_to_clone()
    lock = clone / ".git/index.lock"
    with lock.open("w"):
        menu("r", "c")
        click(find("Clean up"))
        wait_for(lambda: any("still uses index.lock" in node.name and "Ready" in node.name for node in descendants(app)))
        assert lock.exists()
    return_to_clone()
    menu("r", "c")
    click(find("Clean up"))
    showing(lambda name: "Removed index.lock" in name)
    assert not lock.exists()
    click(find("All commits"))
    find("Initial commit")
    menu_option("History", 4)  # First Parent Only
    wait_for(lambda: settings().get("history", {}).get("first_parent"))
    return_to_clone()
    menu_option("History", 4)  # First Parent Only
    wait_for(lambda: not settings().get("history", {}).get("first_parent"))
    return_to_clone()
    menu_option("History", 11)  # Search File Contents
    wait_for(lambda: settings().get("history", {}).get("search_contents"))
    return_to_clone()
    menu_option("History", 11)  # Search File Contents
    wait_for(lambda: not settings().get("history", {}).get("search_contents"))
    return_to_clone()
    # Leave the History popover and its tooltip before sending the Repository mnemonic.
    command("xdotool", "mousemove", "1", "1", "key", "Escape")
    menu("r", "r")
    click(find("Remove"))
    find("Ready  ·  Renamed")
    assert clone.exists()
    menu("w", "m")
    click(find("Remove"))
    find("Ready  ·  git-demo")
    menu("r", "g")
    find("Activity")
    click(find("Close"))
    wait_for(lambda: all(window is None or window.name != "Activity" for window in app))


def check_activity_log():
    command("git", "remote", "add", "origin", str(root / "missing-remote.git"), cwd=git)
    shortcut("F5")
    right_click(reference_label("Remotes", "origin"))
    find("Fetch origin")
    command("xdotool", "key", "Escape")
    command("git", "config", "remote.origin.uploadpack",
            'for i in $(seq 1 200); do [ -f .git/release-fetch ] && break; sleep 0.05; done; git upload-pack', cwd=git)
    click(find("Fetch"))
    def fetching():
        return any("Fetching git-demo" in node.name for node in descendants(app))
    def visible_spinners():
        return {node.name for node in descendants(app)
                if node.name.startswith("Working in ") and node.getState().contains(pyatspi.STATE_SHOWING)}

    expected = {"Working in repository git-demo", "Working in workspace Personal"}
    wait_for(fetching)
    wait_for(lambda: visible_spinners() == expected)
    open_menu("r")
    command("xdotool", "key", "c")
    assert not any(node.name == "Clean up" for node in descendants(app))
    command("xdotool", "key", "Escape")
    shortcut("ctrl+Tab")
    find("Working copy  (1)")
    assert fetching()
    wait_for(lambda: visible_spinners() == expected)
    shortcut("ctrl+Tab")
    find("Unstaged  (1)")
    (git / ".git/release-fetch").touch()
    command("git", "config", "--unset", "remote.origin.uploadpack", cwd=git)
    status = wait_for(lambda: next((node for node in descendants(app)
                                    if "missing-remote.git" in node.name and "Ready" in node.name), None))
    wait_for(lambda: not visible_spinners())
    click(status)
    wait_for(lambda: " fetch" in activity_report() and "status --porcelain" in activity_report())
    report = activity_report()
    details, commands = report.split("Commands, newest first")
    assert "missing-remote.git" in details and "git-demo" in details
    assert "exit 128" in commands and "missing-remote.git" in commands
    assert commands.index(" fetch") < commands.rindex("status --porcelain")
    shortcut("ctrl+Tab")
    find("Ready  ·  svn-demo")
    assert activity_report() == report
    click(find("Close"))
    wait_for(lambda: all(window is None or window.name != "Activity" for window in app))
    settled("svn-demo")
    click(find("Personal"))
    click(find("Activity log…"))
    wait_for(lambda: "Ready  ·  svn-demo" in activity_report())
    click(find("Close"))
    wait_for(lambda: all(window is None or window.name != "Activity" for window in app))
    click(find("git-demo"))
    find("Ready  ·  git-demo")


def check_conflict(repository):
    filename = repository / "example.txt"
    def run_git(*args):
        return command("git", *args, cwd=repository)
    run_git("config", "user.name", "Linux Test")
    run_git("config", "user.email", "test@example.org")
    def lines(first, last):
        return f"{first}\nsame\nsame two\nsame three\nsame four\n{last}\n"
    branch = run_git("branch", "--show-current")
    filename.write_text(lines("base one", "base two"))
    run_git("commit", "-qam", "Conflict base")
    run_git("switch", "-qc", "alternate")
    filename.write_text(lines("alternate one", "alternate two"))
    merged = repository / "merged.txt"
    merged.write_text("merged cleanly\n")
    run_git("add", "merged.txt")
    run_git("commit", "-qam", "Other version")
    run_git("switch", "-q", branch)
    filename.write_text(lines("local one", "local two"))
    run_git("commit", "-qam", "Local version")
    assert subprocess.run(["git", "merge", "alternate"], cwd=repository).returncode == 1
    shortcut("F5")
    find("Conflict 1 of 2")
    wait_for(lambda: any(f"Ours · HEAD ({branch})" in node.queryText().getText(0, -1) and "Theirs · alternate" in node.queryText().getText(0, -1)
                         for node in descendants(app) if node.getRole() == pyatspi.ROLE_TEXT))
    find("Next conflict")
    shortcut("F7")
    find("Conflict 2 of 2")
    shortcut("shift+F7")
    find("Conflict 1 of 2")
    right_click_diff_line("local one")
    find("Take Ours")
    find("Take Theirs")
    click(find("Take Both (Ours First)"))
    wait_for(lambda: filename.read_text().startswith("local one\nalternate one\nsame\n"))
    find("Conflict 1 of 1")
    click(wait_for(lambda: next((node for node in descendants(app) if node.name == "Take Theirs" and node.getRole() == pyatspi.ROLE_PUSH_BUTTON), None)))
    wait_for(lambda: filename.read_text() == "local one\nalternate one\nsame\nsame two\nsame three\nsame four\nalternate two\n")
    wait_for(lambda: any("Ready" in node.name for node in descendants(app)))
    right_click(find("example.txt"))
    find("Resolve Using Mine…")
    find("Resolve Using Theirs…")
    click(find("Mark as Resolved"))
    wait_for(lambda: run_git("ls-files", "-u") == "")
    wait_for(lambda: any("Ready" in node.name for node in descendants(app)))
    merged.write_text("edited after the merge started\n")
    click(find("Abort…"))
    click(find("Abort"))
    click(find("Discard and Abort"))
    wait_for(lambda: not (repository / ".git/MERGE_HEAD").exists())
    assert not merged.exists()
    find("Unstaged  (0)")


def commit(button, message):
    entry = wait_for(lambda: next((node for node in descendants(find(button).parent)
                                   if node.getState().contains(pyatspi.STATE_EDITABLE)), None))
    assert not find(button).getState().contains(pyatspi.STATE_SENSITIVE)
    entry.queryEditableText().setTextContents(message)
    wait_for(lambda: find(button).getState().contains(pyatspi.STATE_SENSITIVE))
    click(find(button))


os.environ.update(GDK_BACKEND="x11", GTK_A11Y="atspi")
if "WSL_DISTRO_NAME" not in os.environ and "WSL_INTEROP" not in os.environ:
    os.environ.setdefault("GSK_RENDERER", "cairo")
Path(".temp").mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=".temp") as directory:
    root = Path(directory).resolve()
    os.environ.update(HOME=str(root), XDG_CONFIG_HOME=str(root / "config"), GSETTINGS_BACKEND="keyfile")
    terminal, terminal_report = root / "terminal", root / "terminal.txt"
    terminal.write_text(f"#!/bin/sh\npwd > '{terminal_report}'\n")
    terminal.chmod(0o755)
    os.environ["TERMINAL"] = str(terminal)
    private_key = root / ".ssh" / ".test-key"
    private_key.parent.mkdir()
    private_key.touch()
    private_key.chmod(0o644)
    git = root / "git-demo"
    svn = root / "svn-demo"
    command("git", "init", "-q", git)
    command("git", "config", "user.name", "Linux Test", cwd=git)
    command("git", "config", "user.email", "test@example.org", cwd=git)
    (git / "example.txt").write_text("initial\n")
    command("git", "add", "example.txt", cwd=git)
    command("git", "commit", "-qm", "Initial commit", cwd=git)
    for subject in ("First checkpoint", "Second checkpoint"):
        command("git", "commit", "--allow-empty", "-qm", subject, cwd=git)
    command("git", "branch", "feature", cwd=git)
    (git / "example.txt").write_text("changed\n")
    command("svnadmin", "create", root / "server")
    command("svn", "checkout", "-q", (root / "server").as_uri(), svn)
    (svn / "sample.txt").write_text("sample\n")
    desktop = pyatspi.Registry.getDesktop(0)
    prompt = ("The authenticity of host 'example.org (192.0.2.1)' can't be established.\n"
              "ED25519 key fingerprint is: SHA256:0123456789012345678901234567890123456789012\n"
              "Are you sure you want to continue connecting (yes/no/[fingerprint])? ")
    for button, expected in [("Cancel", b""), ("Trust Host", b"yes\n")]:
        helper = dict(os.environ, REPOMAN_ASKPASS_KEYS="[]")
        process = subprocess.Popen([sys.argv[1], prompt], env=helper, stdout=subprocess.PIPE)
        try:
            app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
            click(find(button))
            assert process.communicate(timeout=10)[0] == expected
            assert (process.returncode == 0) == bool(expected)
        finally:
            if process.poll() is None:
                process.kill()
                process.wait()
    process = subprocess.Popen([sys.argv[1], git])
    try:
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        find("Ready  ·  git-demo")
        check_menus()
        open_repository_dialog()
        command("xdotool", "key", "Escape")
        wait_for(lambda: repository_dialog() is None)
        dialog = open_repository_dialog()
        command("xdotool", "key", "ctrl+l")
        location = wait_for(lambda: next((node for node in descendants(dialog)
                                          if node.getState().contains(pyatspi.STATE_EDITABLE)
                                          and node.getState().contains(pyatspi.STATE_FOCUSED)), None))
        location.queryEditableText().setTextContents(str(svn))
        command("xdotool", "key", "Return")
        find("Working copy  (1)")
        wait_for(lambda: starred_tabs() == ["git-demo", "svn-demo"])
        click(find("git-demo"))
        find("Unstaged  (1)")
        check_activity_log()
        click(wait_for(lambda: next((node for node in descendants(app) if node.name.endswith("example.txt")), None)))
        wait_for(lambda: any("+changed" in node.queryText().getText(0, -1)
                             for node in descendants(app) if node.getRoleName() == "text"))
        click(find("Unified"))
        find("Side by side")
        click(find("Refresh"))
        find("Ready  ·  git-demo")
        wait_for(lambda: any("+changed" in node.queryText().getText(0, -1)
                             for node in descendants(app) if node.getRoleName() == "text"))
        check_ignore_whitespace(git)
        right_click(find("example.txt"))
        find("Stash Selected Files…")
        find("Discard Unstaged Changes…")
        find("Save as Patch…")
        click(find("Blame example.txt"))
        find("Blame · example.txt")
        wait_for(lambda: any(" │ changed" in node.queryText().getText(0, -1)
                             for node in descendants(app) if node.getRoleName() == "text"))
        click(find("Close"))
        wait_for(lambda: all(window is None or window.name != "Blame · example.txt" for window in app))
        right_click_diff_line("+changed")
        click(find("Stage Block"))
        find("Staged  (1)")
        assert command("git", "diff", "--cached", "--name-only", cwd=git) == "example.txt"
        commit("Commit staged", "Updated example")
        wait_for(lambda: command("git", "log", "-1", "--format=%s", cwd=git) == "Updated example")
        find("Staged  (0)")
        wait_for(lambda: starred_tabs() == ["svn-demo"])
        click(find("All commits"))
        wait_for(lambda: any("Initial commit" in node.name for node in descendants(app)))
        find("Ready  ·  git-demo")
        check_commit_selection()
        right_click(find("Updated example"))
        find("Cherry-pick Commit…")
        find("Bisect: Mark Good")
        click(find("New Tag Here…"))
        tag = find("New tag")
        editors(tag)[0].queryEditableText().setTextContents("smoke-tag")
        click(find("Create"))
        wait_for(lambda: command("git", "tag", cwd=git) == "smoke-tag")
        find("Ready  ·  git-demo")
        tag_label = reference_label("Tags", "smoke-tag")
        right_click(tag_label)
        find("Check Out smoke-tag…")
        find("Push smoke-tag…")
        find("Delete smoke-tag…")
        command("xdotool", "key", "Escape")
        check_branch_cleanup()
        check_repository_info()
        click(find("Changes"))
        wait_for(lambda: any("+changed" in node.queryText().getText(0, -1)
                             for node in descendants(app) if node.getRoleName() == "text"))
        check_file_restore()
        click(find("File Tree"))
        wait_for(lambda: any(node.queryText().getText(0, -1).strip() == "changed"
                             for node in descendants(app) if node.getRoleName() == "text"))
        click(find("Commit"))
        branch = reference_label("Branches", "feature")
        click(branch)
        find("Ready  ·  git-demo")
        assert command("git", "branch", "--show-current", cwd=git) != "feature"
        bounds = branch.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        command("xdotool", "mousemove", str(bounds.x + 30), str(bounds.y + 8), "click", "3")
        click(find("Switch to feature"))
        wait_for(lambda: command("git", "branch", "--show-current", cwd=git) == "feature")
        find("Ready  ·  git-demo")
        check_rebase()
        check_current_commit()
        click(find("Refresh"))
        click(find("svn-demo"))
        find("Working copy  (1)")
        click(wait_for(lambda: next((node for node in descendants(app) if node.name.endswith("sample.txt")), None)))
        click(find("Add"))
        wait_for(lambda: command("svn", "status", cwd=svn).startswith("A"))
        find("Ready  ·  svn-demo")
        click(wait_for(lambda: next((node for node in descendants(app) if node.name.endswith("sample.txt")), None)))
        commit("Commit selected", "Added sample")
        wait_for(lambda: command("svn", "status", cwd=svn) == "")
        find("Ready  ·  svn-demo")
        check_svn_url()
        check_image_diff()
        check_local_changes_menu()
        shortcut("ctrl+Tab")
        find("Ready  ·  git-demo")
        clean_from_local_changes(git, "Untracked", git / "scratch" / "deep" / "junk.txt")
        click(find("Second checkpoint"))
        shortcut("ctrl+5")
        find("example.txt")
        wait_for(lambda: any(node.queryText().getText(0, -1).strip() == "initial"
                             for node in descendants(app) if node.getRoleName() == "text"))
        check_settings_menu()
        menu("s", "g")
        find("Global SSH keys")
        click(find("Browse…"))
        find("Private key")
        window = command("xdotool", "search", "--onlyvisible", "--name", "^Private key$")
        command("xdotool", "windowfocus", window, "key", "alt+Home")
        for name in (private_key.parent.name, private_key.name):
            item = find(name)
            bounds = wait_for(lambda: item.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
                              if item.getState().contains(pyatspi.STATE_SHOWING) else None)
            command("xdotool", "mousemove", "--window", window, str(bounds.x + bounds.width // 2),
                    str(bounds.y + bounds.height // 2), "click", "--repeat", "2", "1")
        wait_for(lambda: all(window is None or window.name != "Private key" for window in app))
        assert command("gsettings", "get", "org.gtk.gtk4.Settings.FileChooser", "show-hidden") == "false"
        click(find("Save"))
        find("Fix Permissions")
        shortcut("Return")
        wait_for(lambda: not any(node.name == "Fix Permissions" for node in descendants(app)))
        assert private_key.stat().st_mode & 0o777 == 0o644
        click(find("Save"))
        click(find("Fix Permissions"))
        wait_for(lambda: private_key.stat().st_mode & 0o777 == 0o600)
        config = root / "config" / "repoman"
        wait_for(lambda: (config / "workspaces.json").exists()
                 and json.loads((config / "workspaces.json").read_text()).get("ssh_keys") == [str(private_key)])
        shortcut("ctrl+q")
        assert process.wait(timeout=10) == 0
        session = json.loads((config / "session.json").read_text())
        assert session["window"]["width"] > 0
        view = session["views"][str(git)]
        assert view["history"] and view["inspector"] == 2 and view["dividers"]["sidebar"] > 0
        assert view["revision"] == command("git", "rev-parse", "feature", cwd=git)
        assert view["historical_file"] == "example.txt"
        (svn / "never-opened.txt").write_text("new")
        process = subprocess.Popen([sys.argv[1]])
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        find("Ready  ·  git-demo")
        wait_for(lambda: starred_tabs() == ["svn-demo"])
        (svn / "never-opened.txt").unlink()
        find("example.txt")
        wait_for(lambda: any(node.queryText().getText(0, -1).strip() == "initial"
                             for node in descendants(app) if node.getRoleName() == "text"))
        shortcut("ctrl+q")
        assert process.wait(timeout=10) == 0

        library = config / "workspaces.json"
        library.write_text("{")
        process = subprocess.Popen([sys.argv[1]])
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        wait_for(lambda: next((node for node in descendants(app) if node.name.startswith("Could not read")
                               and "Restore the backup saved" in node.name and "git-demo" not in node.name), None))
        click(push_button("Cancel"))
        wait_for(lambda: not any("Restore the backup saved" in node.name for node in descendants(app)))
        assert library.read_text() == "{" and not (config / "workspaces.unreadable.json").exists()
        click(push_button("Recover settings"))
        click(push_button("Restore backup"))
        find("Ready  ·  git-demo")
        assert (config / "workspaces.unreadable.json").read_text() == "{"
        shortcut("ctrl+q")
        assert process.wait(timeout=10) == 0

        tools = root / "tools"
        tools.mkdir()
        (tools / "svn").symlink_to(shutil.which("svn"))
        process = subprocess.Popen([sys.argv[1]], env=dict(os.environ, PATH=str(tools), GIT_EXEC_PATH=str(tools)))
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        find("Retry")
        wait_for(lambda: any("sudo apt install git)" in node.name for node in descendants(app)))
        click(find("svn-demo"))
        find("Ready  ·  svn-demo")
        (tools / "svn").unlink()
        click(find("Refresh"))
        find("Retry")
        wait_for(lambda: any("sudo apt install subversion" in node.name for node in descendants(app)))
        (tools / "svn").symlink_to(shutil.which("svn"))
        click(find("Retry"))
        find("Ready  ·  svn-demo")
        click(find("git-demo"))
        find("Retry")
        (tools / "git").symlink_to(shutil.which("git"))
        (git / ".gitattributes").write_text("*.bin filter=lfs\n")
        click(find("Retry"))
        wait_for(lambda: any("sudo apt install git-lfs" in node.name for node in descendants(app)))
        lfs = tools / "git-lfs"
        lfs.write_text("""#!/bin/sh
case "$1" in
    version|fetch) exit 0 ;;
    env) echo "LocalMediaDir=$PWD/.git/lfs/objects" ;;
    smudge) /bin/cat >/dev/null; printf before > .git/lfs/objects/aa/aa/$(printf '%064d' 0 | /usr/bin/tr 0 a) ;;
    locks) echo '[{"id":"42","path":"asset.bin","owner":{"name":"tester"}}]' ;;
    lock) test "$*" = "lock -- example.txt" ;;
    unlock) test "$*" = "unlock -- asset.bin" ;;
    *) exit 1 ;;
esac
""")
        lfs.chmod(0o755)
        click(find("Retry"))
        wait_for(lambda: all(node.name != "Retry" for node in descendants(app)))
        find("Ready  ·  git-demo")
        menu("r", "l", "f")
        showing(lambda name: "Fetched LFS objects" in name)
        menu("r", "l", "l")
        find("asset.bin  ·  tester  ·  #42")
        click(find("Unlock"))
        wait_for(lambda: any("Unlocked asset.bin" in node.name for node in descendants(app)))
        shortcut("ctrl+1")
        (git / "example.txt").write_text("changed after checkout\n")
        shortcut("F5")
        find("Unstaged  (2)")
        find("Ready  ·  git-demo")
        file = wait_for(lambda: next((node for node in descendants(app)
                                     if node.name.endswith("example.txt") and node.getState().contains(pyatspi.STATE_SHOWING)), None))
        bounds = file.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        command("xdotool", "mousemove", str(bounds.x + 10), str(bounds.y + 8), "click", "3")
        click(find("LFS: Lock"))
        wait_for(lambda: any("Locked example.txt" in node.name for node in descendants(app)))
        def pointer(letter, size):
            return f"version https://git-lfs.github.com/spec/v1\noid sha256:{letter * 64}\nsize {size}\n"

        cache = git / ".git/lfs/objects"
        (cache / "aa/aa").mkdir(parents=True)
        (cache / "bb/bb").mkdir(parents=True)
        (cache / "bb/bb" / ("b" * 64)).write_text("after")
        (git / "example.txt").write_text(pointer("a", 6))
        command("git", "add", "example.txt", cwd=git)
        (git / "example.txt").write_text(pointer("b", 5))
        shortcut("F5")
        click(find("Download"))
        find("External diff")
        wait_for(lambda: any("+after" in node.queryText().getText(0, -1)
                             for node in descendants(app) if node.getRoleName() == "text"))
        header = struct.pack("<2sIHHIIIIHHIIIIII", b"BM", 58, 0, 0, 54, 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0)
        for letter, color in [("c", [255, 0, 0, 0]), ("d", [0, 0, 255, 0])]:
            folder = cache / (letter * 2) / (letter * 2)
            folder.mkdir(parents=True)
            (folder / (letter * 64)).write_bytes(header + bytes(color))
            (git / "example.txt").write_text(pointer(letter, 58))
            if letter == "c":
                command("git", "add", "example.txt", cwd=git)
        shortcut("F5")
        click(find("Wipe"))
        click(find("Side by side"))
        find("Wipe")
        shortcut("ctrl+q")
        assert process.wait(timeout=10) == 0

        trust_home = root / "trust"
        trust_home.mkdir()
        config = trust_home / "global.gitconfig"
        rejected = trust_home / "rejected"
        command("git", "init", "-q", rejected)
        isolated = dict(os.environ, HOME=str(trust_home), XDG_CONFIG_HOME=str(trust_home / "config"),
                        GIT_CONFIG_GLOBAL=str(config), GIT_CONFIG_NOSYSTEM="1", GIT_TEST_ASSUME_DIFFERENT_OWNER="1")
        process = subprocess.Popen([sys.argv[1], rejected, git], env=isolated)
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        for folder, key in [(rejected, "Escape"), (git, "Return")]:
            wait_for(lambda: any(str(folder) in node.name and "safe.directory" in node.name for node in descendants(app)))
            window = command("xdotool", "search", "--onlyvisible", "--pid", str(process.pid)).splitlines()[-1]
            command("xdotool", "windowfocus", "--sync", window)
            for arrow, label in [(None, "Cancel"), ("Right", "Trust folder"), ("Left", "Cancel"), ("Right", "Trust folder")]:
                if arrow:
                    command("xdotool", "key", arrow)
                wait_for(lambda: any(node.name == label and node.getState().contains(pyatspi.STATE_FOCUSED)
                                     for node in descendants(app)))
            command("xdotool", "key", key)
        find("Ready  ·  git-demo")
        assert command("git", "config", "--file", config, "--get-all", "safe.directory") == str(git)
        assert not any(node.name == rejected.name for node in descendants(app))
        shortcut("ctrl+q")
        assert process.wait(timeout=10) == 0

        plain = root / "plain"
        plain.mkdir()
        (plain / "notes.txt").write_text("notes\n")
        outside = dict(os.environ, GIT_CEILING_DIRECTORIES=str(root))
        process = subprocess.Popen([sys.argv[1], plain], env=outside)
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        wait_for(lambda: any(str(plain) in node.name and "git init" in node.name for node in descendants(app)))
        click(push_button("Cancel"))
        wait_for(lambda: not any("git init" in node.name for node in descendants(app)))
        assert not (plain / ".git").exists() and not any(node.name == plain.name for node in descendants(app))
        shortcut("ctrl+q")
        assert process.wait(timeout=10) == 0
        process = subprocess.Popen([sys.argv[1], plain], env=outside)
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        click(push_button("Create repository"))
        find("Ready  ·  plain")
        staged = lambda: command("git", "diff", "--cached", "--name-only", cwd=plain)
        shortcut("ctrl+shift+s")
        wait_for(lambda: staged() == "notes.txt")
        find("Ready  ·  plain")
        shortcut("ctrl+shift+u")
        wait_for(lambda: staged() == "")
        find("Ready  ·  plain")
        menu("r", "s")
        wait_for(lambda: staged() == "notes.txt")
        find("Ready  ·  plain")
        gate, held, entered = (plain / ".git" / name for name in ("gate.sh", "held", "entered"))
        gate.write_text(f"#!/bin/sh\ntouch '{entered}'\nwhile [ -f '{held}' ]; do sleep 0.05; done\nexit 1\n")
        gate.chmod(0o755)
        held.touch()
        command("git", "config", "core.fsmonitor", gate, cwd=plain)
        shortcut("F5")
        wait_for(entered.exists)
        right_click(showing(lambda name: name.startswith("Local changes")))
        click(find("Unstage All"))
        wait_for(lambda: any("Starts when the refresh finishes" in node.name for node in descendants(app)))
        held.unlink()
        wait_for(lambda: staged() == "")
        find("Ready  ·  plain")
        shortcut("ctrl+q")
        assert process.wait(timeout=10) == 0

        parent = root / "parent"
        command("git", "init", "-q", parent)
        command("git", "-c", "protocol.file.allow=always", "submodule", "add", "-q", git, "common", cwd=parent)
        module = parent / "common"
        branch = command("git", "branch", "--show-current", cwd=module)
        command("git", "worktree", "add", "-qb", "topic", root / "linked", cwd=module)
        process = subprocess.Popen([sys.argv[1], module])
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        find("Ready  ·  common")
        wait_for(lambda: any(node.name.endswith("linked  topic") for node in descendants(app)))
        assert not any(node.name.endswith(f"common  {branch}") for node in descendants(app))
        process.terminate()
        process.wait(timeout=5)

        process = subprocess.Popen([sys.argv[1], parent], env=dict(os.environ, GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow", GIT_CONFIG_VALUE_0="always"))
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        find("Ready  ·  parent")
        check_submodule_editing(parent, module)
        check_submodules_follow_branches(parent, module)
        untracked = module / "untracked.txt"
        untracked.write_text("keep me\n")
        for kept in (True, False):
            right_click(reference_label("Submodules", "common"))
            click(find("Remove common…"))
            click(find("Continue"))
            wait_for(lambda: any("hasn't recorded" in node.name for node in descendants(app)) if kept else not module.exists())
            assert module.exists() == kept
            untracked.unlink(missing_ok=True)
        print("Menus, context actions, branch cleanup, repository info, shallow clones, publishing a new branch, new branch on a detached HEAD, force push, remote branch deletion, file restore, rebase, current commit, image diffs, blame, diff blocks, conflicts, tags, LFS, submodule removal, submodule editing, submodules following branches, remote and SVN URLs, menus during a refresh, busy states, open repository, new repository, stage all, activity log, Git, SVN, split and unified diffs, changed words, ignored whitespace, local changes menu, history, checkout, shortcuts, hidden SSH keys, settings, session restoration, workspace backup and tool detection passed")
    except Exception:
        print("repoman exit status", process.poll())
        if process.poll() is None and "app" in globals():
            print([(node.getRoleName(), node.name) for node in descendants(app) if node.name])
        raise
    finally:
        process.terminate()
        process.wait(timeout=5)
