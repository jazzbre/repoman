from harness import *

git = fixture / "Git café"
svn = fixture / "SVN project"
nested = git / "inner folder"
inner_file = nested / "example.txt"
gate = fixture / "detect.gate"


def drop(*paths, occupied=False):
    strip = control(ID.REPOSITORIES)
    assert u.GetWindowLongW(strip, -20) & 0x10 and not u.GetWindowLongW(main, -20) & 0x10, "only the tab strip accepts drops"
    strip_bounds = w.RECT()
    u.GetWindowRect(strip, c.byref(strip_bounds))
    offset_x = 20 if occupied else min(480, (strip_bounds.right - strip_bounds.left) // 2)
    drop_files(strip, (offset_x, 10), *paths)


def tabs():
    return send(control(ID.REPOSITORIES), 0x18B, 0, 0)


def active_tabs(name, expected):
    return label(ID.TITLE) == name and tabs() == expected


def strip_ink():
    image = capture(control(ID.REPOSITORIES))
    _, width, height, pixels = image
    background = pixels[0:3]
    return sum(1 for offset in range(0, len(pixels), 4) if pixels[offset:offset + 3] != background)


def drops_open_tabs():
    drop(nested)
    ready(git.name, 1)
    assert tabs() == 1
    drop(svn, occupied=True)
    ready(svn.name, 0)
    assert tabs() == 2
    drop(git, occupied=True)
    ready(git.name, 1)
    assert tabs() == 2, "a duplicate drop selects the existing tab"
    drop(inner_file)
    wait(lambda: "Could not open" in status() and str(inner_file) in status(), "a file inside a repository is rejected")
    assert active_tabs(git.name, 2)
    empty = fixture / "no repository"
    empty.mkdir()
    drop(empty, svn)
    answer(wait(prompt_box, "offer to create a repository in the folder without one"), IDNO)
    ready(svn.name, 0)
    assert tabs() == 2 and not any(empty.iterdir())


def drop_keeps_its_workspace():
    gate.touch()
    drop(git)
    wait(lambda: gate.with_suffix(".entered").exists() and "Development" in status(), "delayed detection")
    choose(ID.WORKSPACE, 1)
    wait(lambda: active_tabs("Other", 0), "workspace switch while detection is delayed")
    drop(svn)
    assert active_tabs("Other", 0)
    gate.unlink()
    ready(svn.name, 0)
    assert tabs() == 1
    wait(lambda: "Ready" in status(), "all settings saved")
    first, second = saved_library()["workspaces"]
    assert [Path(entry["root"]) for entry in first["repositories"]] == [git, svn]
    assert [Path(entry["root"]) for entry in second["repositories"]] == [svn]
    assert {name: Path(path) for name, path in saved_session()["active_repositories"].items()} == {"Development": git, "Other": svn}
    close()
    start_at()
    ready(svn.name, 0)
    assert tabs() == 1
    choose(ID.WORKSPACE, 0)
    ready(git.name, 1)
    assert tabs() == 2
    close()


def tab_strip_stays_painted_while_a_large_repository_opens():
    gamma = git_repository(fixture / "Gamma", {"file.txt": "Gamma\n"}, "base")
    commit_id = g("rev-parse", "HEAD", cwd=gamma)
    packed = "".join(f"{commit_id} refs/heads/feature/branch_{index:04}\n" for index in range(1500))
    (gamma / ".git/packed-refs").write_text("# pack-refs with: peeled fully-peeled sorted \n" + packed, encoding="utf-8", newline="\n")
    write(gamma / "file.txt", "changed\n")
    start_at(git)
    time.sleep(0.5)
    drop(gamma, occupied=True)
    painted = []
    started = time.perf_counter()
    while time.perf_counter() - started < 6:
        painted.append(strip_ink())
        time.sleep(0.02)
    shot(control(ID.REPOSITORIES), "repository-drop-strip.png")
    typical = sorted(painted)[len(painted) // 2]
    blank = [ink for ink in painted if ink < typical * 0.5]
    assert typical > 0 and not blank, f"{len(blank)} of {len(painted)} samples showed a blank tab strip: {painted}"


def body():
    build_tool("git_gate.rs", "git")
    env.update(REAL_GIT=shutil.which("git", path=os.environ["PATH"]), DROP_TEST_GATE=str(gate), GIT_CEILING_DIRECTORIES=str(fixture))
    git_repository(git)
    write(inner_file, "work in progress\n")
    svn_repository(svn)
    library.write_text(json.dumps({"workspaces": [{"name": "Development"}, {"name": "Other"}]}), encoding="utf8")
    start_at()
    wait(lambda: active_tabs("Development", 0) and enable(ID.ADD_REPO), "empty workspace ready")
    drops_open_tabs()
    drop_keeps_its_workspace()
    tab_strip_stays_painted_while_a_large_repository_opens()


try:
    test(body)
finally:
    gate.unlink(missing_ok=True)
