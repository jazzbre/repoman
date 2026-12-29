import secrets
from harness import *

WINDOWS_SSH = Path(os.environ["SystemRoot"]) / "System32/OpenSSH"

alpha = fixture / "Alpha"
beta = fixture / "Beta"
working_copy = fixture / "Svn working copy"
key = fixture / "fixture key"
secret = "tëst " + secrets.token_hex(12)
installed = fixture / "RepoMan test install/RepoMan.exe"
server = None


def paramiko_python():
    for command_line in ([sys.executable], ["py", "-3.6"], ["py", "-3"]):
        probe = subprocess.run([*command_line, "-c", "import paramiko,sys;print(sys.executable)"], capture_output=True, text=True)
        if probe.returncode == 0:
            return probe.stdout.strip()
    raise AssertionError("This test needs a Python with paramiko for its SSH server")


def unlock_prompt():
    return wait(lambda: next((h for h, t in windows() if t.startswith("Unlock SSH key")), None), "unlock dialog", 12)


def unlock(box, password, remember=False):
    set_text(child(box, 301), password)
    send(child(box, 305), 0xF1, int(remember), 0)
    post(box, 0x111, IDOK, 0)


def fetched():
    wait(lambda: enable(ID.FETCH) and "Ready" in status() and "Fetch" not in status().split("Ready")[0], "fetch completion", 12)
    assert "Fetched" in status() or "fetch complete" in status().lower(), status()


def fetch():
    wait(lambda: enable(ID.FETCH), "fetch available")
    command(ID.FETCH)
    wait(lambda: "Fetching" in status() or not enable(ID.FETCH), "fetch started")


def open_alpha():
    start_at(executable=installed)
    ready("Alpha", 0)


def start_server():
    global server
    server = subprocess.Popen([paramiko_python(), str(TESTS / "tools/ssh_fixture_server.py"), str(fixture)], env=dict(env, APPDATA=os.environ["APPDATA"]))
    wait(lambda: (fixture / "port").exists(), "SSH server listening")
    port = (fixture / "port").read_text()
    config = Path(env["PROGRAMDATA"]) / "ssh/ssh_config"
    write(config, 'Host repoman-fixture\n    HostName 127.0.0.1\n    Port ' + port + '\n    UserKnownHostsFile "' + (fixture / "hosts").as_posix() + '"\n    IdentityAgent none\n')
    run("icacls", str(config), "/inheritance:r", "/grant:r", run("whoami") + ":F")
    assert "port " + port in run(str(WINDOWS_SSH / "ssh.exe"), "-G", "repoman-fixture")


def wrong_passphrase_cancel_and_parallel_fetch():
    open_alpha()
    command(ID.GLOBAL_KEYS)
    editor = dialog("Global SSH keys")
    u.GetWindow.argtypes = [w.HWND, w.UINT]
    u.GetWindow.restype = w.HWND
    assert u.GetWindow(editor, 4) == main.handle and u.IsWindowEnabled(main)
    post(editor, 0x111, IDCANCEL, 0)
    wait(lambda: menu_enabled(ID.GLOBAL_KEYS), "key editor cancelled")
    fetch()
    box = unlock_prompt()
    assert send(child(box, 305), 0xF0, 0, 0) == 0
    assert u.IsWindowEnabled(main)
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Second workspace" and "passphrase for Alpha" in status(), "other workspace responsive")
    choose(ID.WORKSPACE, 0)
    wait(lambda: label(ID.TITLE) == "Alpha", "return to the first workspace")
    choose(ID.REPOSITORIES, 1)
    wait(lambda: label(ID.TITLE) == "Beta" and "passphrase for Alpha" in status(), "other repository responsive")
    unlock(box, "wrong test passphrase", True)
    box = wait(lambda: next((h for h, t in windows() if t.startswith("Unlock SSH key") and "Try again" in text(child(h, 307))), None), "wrong passphrase retry", 12)
    assert send(child(box, 305), 0xF0, 0, 0) == 1, "remember stays ticked on retry"
    post(box, 0x111, IDCANCEL, 0)
    choose(ID.REPOSITORIES, 0)
    wait(lambda: enable(ID.FETCH) and "canceled" in status(), "cancel restores fetch")
    fetch()
    box = unlock_prompt()
    choose(ID.REPOSITORIES, 1)
    ready("Beta", 0)
    fetch()
    wait(lambda: "Fetching Beta" in status() and "Fetching Alpha" in status(), "parallel fetch")
    unlock(box, secret)
    fetched()
    choose(ID.REPOSITORIES, 0)
    ready("Alpha", 0)
    fetched()
    fetch()
    fetched()
    g("rev-parse", "--verify", "refs/remotes/origin/" + g("branch", "--show-current", cwd=alpha), cwd=alpha)
    close()


def remembered_forget_and_svn():
    open_alpha()
    fetch()
    unlock(unlock_prompt(), secret, True)
    fetched()
    close()
    open_alpha()
    fetch()
    fetched()
    command(ID.FORGET_PASSPHRASE)
    forget = dialog("Forget SSH passphrase")
    remembered, _ = combo_items(forget, 306)
    assert str(key) in remembered, remembered
    choose_combo(forget, 306, remembered.index(str(key)))
    assert text(child(forget, 306)) == str(key), "only the fixture key may be forgotten"
    post(forget, 0x111, IDOK, 0)
    wait(lambda: "Forgot the SSH" in status(), "forget")
    fetch()
    post(unlock_prompt(), 0x10, 0, 0)
    wait(lambda: enable(ID.FETCH) and "canceled" in status(), "cancel by closing")
    choose(ID.REPOSITORIES, 2)
    ready("Svn working copy", 0)
    command(ID.HISTORY_PAGE_BUTTON)
    unlock(unlock_prompt(), secret)
    wait(lambda: count(ID.HISTORY_LIST) > 0, "SVN log rows", 12)
    wait(lambda: "fixture svn revision" in label(ID.REVISION_SUMMARY), "SVN revision details")
    choose(ID.REPOSITORIES, 0)
    ready("Alpha", 0)
    fetch()
    fetched()


def answer_host_prompt(response):
    # The OpenSSH helper displays the message box in a separate process.
    def find_prompt():
        matches = []

        @enum_proc
        def inspect(window, _):
            if title(window) == "Trust SSH host?" and u.IsWindowVisible(window):
                if any("127.0.0.1" in text(control) and "SHA256:" in text(control) for control in descendants(window)):
                    matches.append(window)
            return True

        u.EnumWindows(inspect, 0)
        return next(iter(matches), None)

    post(wait(find_prompt, "SSH host confirmation", 12), 0x111, response, 0)


def rotated_and_unknown_host():
    updated = "changed " + secrets.token_hex(8)
    run(str(WINDOWS_SSH / "ssh-keygen.exe"), "-p", "-f", str(key), "-P", secret, "-N", updated)
    fetch()
    box = unlock_prompt()
    assert "no longer unlocks" in text(child(box, 307))
    unlock(box, updated)
    fetched()
    run(str(WINDOWS_SSH / "ssh-keygen.exe"), "-p", "-f", str(key), "-P", updated, "-N", "")
    fetch()
    fetched()
    (fixture / "hosts").write_text("")
    fetch()
    answer_host_prompt(IDNO)
    wait(lambda: enable(ID.FETCH) and "Fetching failed" in status(), "unknown host rejected", 12)
    command(ID.ACTIVITY_LOG)
    activity = dialog("Activity")
    assert any("Host key verification failed" in text(hwnd) for hwnd in descendants(activity)), "the activity log shows the host key error"
    post(activity, 0x111, IDCANCEL, 0)
    assert not any(t.startswith("Unlock SSH key") for _, t in windows())
    assert not (fixture / "hosts").read_text()
    fetch()
    answer_host_prompt(IDYES)
    fetched()
    assert (fixture / "hosts").read_text()
    fetch()
    fetched()
    close()
    assert not any(secret in path.read_text(encoding="utf-8") for path in profile.glob("*.json")), "no passphrase in the settings"


def body():
    if not (WINDOWS_SSH / "ssh.exe").is_file():
        raise Skip("Windows OpenSSH is not installed")
    env.update(PROGRAMDATA=str(fixture / "programdata"), PATH=f"{WINDOWS_SSH}{os.pathsep}{env['PATH']}")
    installed.parent.mkdir()
    shutil.copyfile(EXECUTABLE, installed)
    run(str(WINDOWS_SSH / "ssh-keygen.exe"), "-q", "-t", "ecdsa", "-f", str(key), "-N", secret)
    git_repository(alpha, {"one.txt": "test\n"}, "fixture commit")
    run("git", "clone", "-q", "--bare", str(alpha), str(fixture / "server.git"))
    run("git", "clone", "-q", str(alpha), str(beta))
    start_server()
    g("remote", "add", "origin", "test@repoman-fixture:fixture", cwd=alpha)
    g("remote", "set-url", "origin", "test@repoman-fixture:fixture", cwd=beta)
    run("svnadmin", "create", str(fixture / "svnstore"))
    run("svn", "mkdir", (fixture / "svnstore").as_uri() + "/trunk", "-m", "fixture svn revision")
    fake_ssh(svn_root=fixture)
    fake = (tools / "ssh.exe").replace(tools / "fake_ssh.exe")
    env["SVN_SSH"] = fake.as_posix()
    run("svn", "checkout", "svn+ssh://repoman-fixture/svnstore/trunk", str(working_copy))
    env.pop("SVN_SSH")
    library.write_text(json.dumps({"ssh_keys": [str(key)], "workspaces": [
        {"name": "Fixture", "repositories": [{"root": str(path), "kind": "Git"} for path in (alpha, beta)] + [{"root": str(working_copy), "kind": "Svn"}]},
        {"name": "Second workspace"}]}), encoding="utf8")
    session.write_text(json.dumps({"active_workspace": "Fixture", "active_repositories": {"Fixture": str(alpha)}}), encoding="utf8")
    wrong_passphrase_cancel_and_parallel_fetch()
    remembered_forget_and_svn()
    rotated_and_unknown_host()


def stop_server_and_forget_key():
    if server is not None and server.poll() is None:
        server.kill()
        server.wait()
    subprocess.run(["cmdkey", "/delete:RepoMan/SSH/" + str(key)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


cleanups.append(stop_server_and_forget_key)
test(body)
