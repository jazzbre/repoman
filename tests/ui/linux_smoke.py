"""Run with xvfb-run -a dbus-run-session -- python3 tests/ui/linux_smoke.py PATH_TO_REPOMAN."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

import pyatspi
from gi.repository import GLib


def command(*args, cwd=None):
    return subprocess.check_output(args, cwd=cwd, text=True).strip()


def wait_for(predicate):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        try:
            result = predicate()
        except GLib.Error:
            # AT-SPI can retire a widget between listing and inspecting it.
            result = None
        if result:
            return result
        time.sleep(0.1)
    raise AssertionError("Timed out waiting for RepoMan")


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


def shortcut(keys):
    window = command("xdotool", "search", "--onlyvisible", "--pid", str(process.pid),
                     "--name", "^RepoMan$").splitlines()[0]
    command("xdotool", "windowfocus", window, "key", "--clearmodifiers", keys)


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


def check_activity_log():
    command("git", "remote", "add", "origin", str(root / "missing-remote.git"), cwd=git)
    click(find("Fetch"))
    status = wait_for(lambda: next((node for node in descendants(app)
                                    if "missing-remote.git" in node.name and "Ready" in node.name), None))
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
    click(find("Personal"))
    click(find("Activity log…"))
    wait_for(lambda: "Ready  ·  svn-demo" in activity_report())
    click(find("Close"))
    wait_for(lambda: all(window is None or window.name != "Activity" for window in app))
    click(find("git-demo"))
    find("Ready  ·  git-demo")


def commit(button, message):
    entry = wait_for(lambda: next((node for node in descendants(find(button).parent)
                                   if node.getState().contains(pyatspi.STATE_EDITABLE)), None))
    entry.queryEditableText().setTextContents(message)
    click(find(button))


os.environ.update(GDK_BACKEND="x11", GTK_A11Y="atspi")
if "WSL_DISTRO_NAME" not in os.environ and "WSL_INTEROP" not in os.environ:
    os.environ.setdefault("GSK_RENDERER", "cairo")
Path(".temp").mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=".temp") as directory:
    root = Path(directory).resolve()
    os.environ.update(HOME=str(root), XDG_CONFIG_HOME=str(root / "config"), GSETTINGS_BACKEND="keyfile")
    private_key = root / ".ssh" / ".test-key"
    private_key.parent.mkdir()
    private_key.touch()
    git = root / "git-demo"
    svn = root / "svn-demo"
    command("git", "init", "-q", git)
    command("git", "config", "user.name", "Linux Test", cwd=git)
    command("git", "config", "user.email", "test@example.org", cwd=git)
    (git / "example.txt").write_text("initial\n")
    command("git", "add", "example.txt", cwd=git)
    command("git", "commit", "-qm", "Initial commit", cwd=git)
    command("git", "branch", "feature", cwd=git)
    (git / "example.txt").write_text("changed\n")
    command("svnadmin", "create", root / "server")
    command("svn", "checkout", "-q", (root / "server").as_uri(), svn)
    (svn / "sample.txt").write_text("sample\n")
    desktop = pyatspi.Registry.getDesktop(0)
    process = subprocess.Popen([sys.argv[1], git])
    try:
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        find("Ready  ·  git-demo")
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
        click(find("Stage"))
        find("Staged  (1)")
        assert command("git", "diff", "--cached", "--name-only", cwd=git) == "example.txt"
        commit("Commit staged", "Updated example")
        wait_for(lambda: command("git", "log", "-1", "--format=%s", cwd=git) == "Updated example")
        find("Staged  (0)")
        click(find("All commits"))
        wait_for(lambda: any("Initial commit" in node.name for node in descendants(app)))
        find("Ready  ·  git-demo")
        row = find("Updated example").parent
        while row.getRoleName() != "list item":
            row = row.parent
        row.parent.querySelection().selectChild(row.getIndexInParent())
        click(find("Changes"))
        wait_for(lambda: any("+changed" in node.queryText().getText(0, -1)
                             for node in descendants(app) if node.getRoleName() == "text"))
        click(find("File Tree"))
        wait_for(lambda: any(node.queryText().getText(0, -1).strip() == "changed"
                             for node in descendants(app) if node.getRoleName() == "text"))
        click(find("Commit"))
        branch = wait_for(lambda: next((node for node in descendants(app) if node.name.endswith("  feature")), None))
        click(branch)
        find("Ready  ·  git-demo")
        assert command("git", "branch", "--show-current", cwd=git) != "feature"
        bounds = branch.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        command("xdotool", "mousemove", str(bounds.x + 30), str(bounds.y + 8), "click", "3")
        click(find("Check out branch…"))
        click(find("Check out"))
        wait_for(lambda: command("git", "branch", "--show-current", cwd=git) == "feature")
        find("Ready  ·  git-demo")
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
        shortcut("ctrl+Tab")
        find("Ready  ·  git-demo")
        shortcut("ctrl+5")
        find("example.txt")
        click(find("Appearance"))
        find("Color scheme")
        click(find("Save"))
        click(find("SSH keys"))
        find("Global")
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
        config = root / "config" / "repoman"
        wait_for(lambda: json.loads((config / "workspaces.json").read_text()).get("ssh_keys") == [str(private_key)])
        shortcut("ctrl+q")
        assert process.wait(timeout=10) == 0
        session = json.loads((config / "session.json").read_text())
        assert session["window"]["width"] > 0
        view = session["views"][str(git)]
        assert view["history"] and view["inspector"] == 2 and view["dividers"]["sidebar"] > 0
        assert view["historical_file"] == "example.txt"
        process = subprocess.Popen([sys.argv[1]])
        app = wait_for(lambda: next((item for item in desktop if item.get_process_id() == process.pid), None))
        find("Ready  ·  git-demo")
        find("example.txt")
        wait_for(lambda: any(node.queryText().getText(0, -1).strip() == "initial"
                             for node in descendants(app) if node.getRoleName() == "text"))
        print("Open repository, activity log, Git, SVN, split and unified diffs, history, checkout, shortcuts, hidden SSH keys, settings and session restoration passed")
    except Exception:
        if process.poll() is None and "app" in globals():
            print([(node.getRoleName(), node.name) for node in descendants(app) if node.name])
        raise
    finally:
        process.terminate()
        process.wait(timeout=5)
