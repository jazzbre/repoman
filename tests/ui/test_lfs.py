from harness import *

LFS_MENU = [ID.LFS_FETCH, ID.LFS_PULL, ID.LFS_PRUNE, ID.LFS_LOCKS]
plain = fixture / "Plain"
remote = fixture / "remote.git"


def lfs_repository():
    git_repository(git)
    g("lfs", "install", "--local")
    g("lfs", "track", "*.bin")
    git_commit(git, "assets", {"a.bin": "abc"})
    run("git", "init", "-q", "--bare", str(remote))
    g("remote", "add", "origin", str(remote))
    g("push", "-q", "origin", "main")


def menu_finished(id, expected):
    command(id)
    wait(lambda: expected in status(), f"{expected} in the status bar, status={status()!r}")
    settled()


def body():
    lfs_repository()
    git_repository(plain, {"a.txt": "a\n"})
    write(git / "a.bin", "abcdef")
    workspaces(("Tests", [plain, git]))
    start_at(plain)
    ready(plain.name, 0)
    settled()
    assert not any(menu_enabled(id) for id in LFS_MENU), "LFS menu is off without LFS"

    choose(ID.REPOSITORIES, 1)
    ready(git.name, 1)
    settled()
    wait(lambda: all(menu_enabled(id) for id in LFS_MENU), "LFS menu on in an LFS repository")

    chosen(paths().index("a.bin"))
    unified_diff()
    wait(lambda: "LFS object (6 bytes)" in diff_text(), f"pointer diff described, diff={diff_text()!r}")
    assert "-LFS object (3 bytes)" in diff_text() and "oid sha256" not in diff_text(), diff_text()
    shot(main, "lfs-diff.png")

    menu = file_menu("a.bin")
    assert {MENU.LfsLock, MENU.LfsUnlock} <= set(menu[2]), menu[2]
    click(menu, MENU.LfsLock)
    wait(lambda: "file://" in status() or "lock" in status().lower() and "fail" in status().lower(), f"lock needs an LFS server, status={status()!r}")
    settled()

    menu_finished(ID.LFS_FETCH, "Fetched LFS objects.")
    menu_finished(ID.LFS_PULL, "Pulled LFS objects.")
    menu_finished(ID.LFS_PRUNE, "Pruned old LFS objects.")

    g("remote", "remove", "origin")
    menu_finished(ID.LFS_LOCKS, "No files are locked")


test(body)
