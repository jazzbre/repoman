from harness import *
import struct
import zlib


def png(color, size=2):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = b"".join(b"\0" + bytes(color) * size for _ in range(size))
    header = struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def targa(color):
    return bytes([0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 0]) + bytes(color)


def bitmap(color):
    header = struct.pack("<2sIHHIIIIHHIIIIII", b"BM", 58, 0, 0, 54, 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0)
    return header + bytes(color)


def shows_images(*captions):
    return visible(ID.LFS_IMAGES) and text(control(ID.LFS_IMAGES)).split("\n") == list(captions)


def history_file(subject):
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) > 0, "history rows")
    settled()
    for row in range(count(ID.HISTORY_LIST)):
        set_item_state(ID.HISTORY_LIST, -1, 0, 0x3)
        set_item_state(ID.HISTORY_LIST, row, 0x3, 0x3)
        try:
            wait(lambda: subject in label(ID.REVISION_SUMMARY), "summary of " + subject, 1)
            break
        except AssertionError:
            continue
    else:
        raise AssertionError("no history row for " + subject)
    settled()
    command(ID.TAB_CHANGES)
    wait(lambda: count(ID.REVISION_FILES) == 1, "changed file of the commit")
    select(0, ID.REVISION_FILES)


def body():
    git_repository(git)
    (git / "logo.png").write_bytes(png([255, 0, 0]))
    git_commit(git, "red logo")
    g("config", "diff.tool", "test")
    g("config", "difftool.test.cmd", 'cat "$LOCAL" "$REMOTE" > .git/comparison')
    (git / "logo.png").write_bytes(png([0, 0, 255], 3))
    (git / "icon.tga").write_bytes(targa([0, 255, 0]))
    svn_repository(svn)
    (svn / "picture.bmp").write_bytes(bitmap([0, 0, 255, 0]))
    s("add", "-q", "picture.bmp")
    s("commit", "-qm", "blue picture")
    (svn / "picture.bmp").write_bytes(bitmap([255, 0, 0, 0]))
    s("commit", "-qm", "red picture")
    s("update", "-q")
    (svn / "picture.bmp").write_bytes(bitmap([0, 255, 0, 0]))
    workspaces(("Tests", [git, svn]))
    start_at(git)
    ready(git.name, 2)
    settled()

    selection_with("logo.png")
    wait(lambda: shows_images("PNG image 2 × 2  (73 bytes)", "PNG image 3 × 3  (72 bytes)"), f"local image change, captions={text(control(ID.LFS_IMAGES))!r}")
    wait(lambda: text(control(ID.LFS_CONTENT)) == "External diff", "external diff offered")
    settled()
    shot(main, "image-diff-local.png")
    press(ID.LFS_CONTENT)
    comparison = git / ".git/comparison"
    wait(lambda: comparison.exists() and comparison.read_bytes() == png([255, 0, 0]) + png([0, 0, 255], 3), "external diff of both versions")
    settled()

    selection_with("icon.tga")
    wait(lambda: shows_images("", "TGA image 1 × 1  (21 bytes)"), f"untracked Targa image, captions={text(control(ID.LFS_IMAGES))!r}")
    wait(lambda: not visible(ID.LFS_CONTENT), "no external diff for a new file")

    g("add", "logo.png")
    command(ID.REFRESH)
    wait(lambda: count(ID.STAGED) == 1, "staged image")
    settled()
    select(0, ID.STAGED)
    wait(lambda: shows_images("PNG image 2 × 2  (73 bytes)", "PNG image 3 × 3  (72 bytes)"), f"staged image change, captions={text(control(ID.LFS_IMAGES))!r}")

    (git / "icon.tga").unlink()
    git_commit(git, "blue logo")
    command(ID.REFRESH)
    history_file("blue logo")
    wait(lambda: shows_images("PNG image 2 × 2  (73 bytes)", "PNG image 3 × 3  (72 bytes)"), f"committed image change, captions={text(control(ID.LFS_IMAGES))!r}")
    settled()
    shot(main, "image-diff-commit.png")

    choose(ID.REPOSITORIES, 1)
    ready(svn.name, 1)
    command(ID.LOCAL_PAGE)
    selection_with("picture.bmp")
    wait(lambda: shows_images("BMP image 1 × 1  (58 bytes)", "BMP image 1 × 1  (58 bytes)"), f"SVN local image change, captions={text(control(ID.LFS_IMAGES))!r}")
    history_file("red picture")
    wait(lambda: shows_images("BMP image 1 × 1  (58 bytes)", "BMP image 1 × 1  (58 bytes)"), f"SVN revision image change, captions={text(control(ID.LFS_IMAGES))!r}")


test(body)
