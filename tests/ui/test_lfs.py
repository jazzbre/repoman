from harness import *
import struct


def bitmap(color):
    header = struct.pack("<2sIHHIIIIHHIIIIII", b"BM", 58, 0, 0, 54, 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0)
    return header + bytes(color)

LFS_MENU = [ID.LFS_FETCH, ID.LFS_PULL, ID.LFS_PRUNE, ID.LFS_LOCKS]
plain = fixture / "Plain"
remote = fixture / "remote.git"


def lfs_repository():
    git_repository(git)
    g("lfs", "install", "--local")
    g("lfs", "track", "*.bin")
    (git / "image.bin").write_bytes(bitmap([0, 0, 255, 0]))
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
    old = next((git / ".git/lfs/objects").glob("*/*/ba7816bf*"))
    old.unlink()
    g("config", "diff.tool", "test")
    g("config", "difftool.test.cmd", 'cat "$LOCAL" "$REMOTE" > .git/comparison')
    write(git / "a.bin", "abcdef")
    (git / "image.bin").write_bytes(bitmap([255, 0, 0, 0]))
    workspaces(("Tests", [plain, git]))
    start_at(plain)
    ready(plain.name, 0)
    settled()
    assert not any(menu_enabled(id) for id in LFS_MENU), "LFS menu is off without LFS"

    choose(ID.REPOSITORIES, 1)
    ready(git.name, 2)
    settled()
    wait(lambda: all(menu_enabled(id) for id in LFS_MENU), "LFS menu on in an LFS repository")

    chosen(0)
    unified_diff()
    wait(lambda: "LFS object (6 bytes)" in diff_text(), f"pointer diff described, diff={diff_text()!r}")
    assert "-LFS object (3 bytes)" in diff_text() and "oid sha256" not in diff_text(), diff_text()
    assert not old.exists()
    wait(lambda: text(control(ID.LFS_CONTENT)) == "Download", "download only on request")
    press(ID.LFS_CONTENT)
    wait(lambda: old.exists() and "+abcdef" in diff_text(), "downloaded content diff")
    assert "-abc" in diff_text() and "ba7816bf8f01" in diff_text()
    settled()
    shot(main, "lfs-diff.png")
    assert text(control(ID.LFS_CONTENT)) == "External diff"
    press(ID.LFS_CONTENT)
    comparison = git / ".git/comparison"
    wait(lambda: comparison.exists() and comparison.read_bytes() == b"abcabcdef", "external comparison of real files")
    settled()

    chosen(1)
    wait(lambda: visible(ID.LFS_IMAGES) and label(ID.DIFF_MODE) == "Split", "image comparison")
    press(ID.DIFF_MODE)
    wait(lambda: visible(ID.LFS_IMAGES) and label(ID.DIFF_MODE) == "Wipe", "side-by-side images")
    press(ID.DIFF_MODE)
    wait(lambda: label(ID.DIFF_MODE) == "Split", "image wipe")
    image = control(ID.LFS_IMAGES)
    send(image, 0x201, 1, 10)
    send(image, 0x200, 1, 100)
    send(image, 0x202, 0, 100)
    assert 0 < u.GetWindowLongW(image, -21) < 10000
    chosen(0)
    wait(lambda: not visible(ID.LFS_IMAGES) and "+abcdef" in diff_text(), "restore text diff")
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
