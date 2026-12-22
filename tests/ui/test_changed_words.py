from harness import *


def shade(ink, line):
    return tuple((ink_part * 55 + line_part * 200) // 255 for ink_part, line_part in zip(ink, line))


ADDED_WORDS = shade((165, 206, 176), (41, 63, 56))
REMOVED_WORDS = shade((227, 170, 165), (72, 46, 54))


def painted(id, color):
    image = painted_capture(control(id))
    _, width, height, _ = image
    return sum(pixel(image, x, y) == color for y in range(0, height, 2) for x in range(0, width, 2))


def text_continues_after(id, words):
    image = painted_capture(control(id))
    _, width, height, _ = image
    marked = [(x, y) for y in range(height) for x in range(width) if pixel(image, x, y) == words]
    right = max(x for x, _ in marked)
    return any(min(pixel(image, x, y)) > 200 for y in {y for _, y in marked} for x in range(right + 1, min(right + 20, width)))


def body():
    repository = git_repository(fixture / "Words", {"code.txt": "same\n\tlet total = price * count;\nreturn first;\n"})
    write(repository / "code.txt", "same\n\tlet total = price * amount;\nreturn first;\n")
    workspaces(("Tests", [repository]))
    start_at(repository)
    ready("Words", 1)
    selection_with("code.txt")
    if label(ID.DIFF_MODE) == "Unified":
        press(ID.DIFF_MODE)
    wait(lambda: u.IsWindowVisible(control(ID.DIFF)), "unified diff shown")
    wait(lambda: painted(ID.DIFF, ADDED_WORDS) and painted(ID.DIFF, REMOVED_WORDS), "changed words marked in the unified diff")
    shot(main, "changed-words-unified.png")
    press(ID.DIFF_MODE)
    wait(lambda: u.IsWindowVisible(control(ID.SPLIT_OLD)), "split diff shown")
    wait(lambda: painted(ID.SPLIT_OLD, REMOVED_WORDS) and painted(ID.SPLIT_NEW, ADDED_WORDS), "changed words marked side by side")
    assert not painted(ID.SPLIT_OLD, ADDED_WORDS) and not painted(ID.SPLIT_NEW, REMOVED_WORDS)
    shot(main, "changed-words-split.png")
    assert text_continues_after(ID.SPLIT_OLD, REMOVED_WORDS) and text_continues_after(ID.SPLIT_NEW, ADDED_WORDS), "a line with a tab is cut off"

    write(repository / "code.txt", "same\nwhile running {\nreturn first;\n")
    command(ID.REFRESH)
    settled()
    wait(lambda: not painted(ID.SPLIT_OLD, REMOVED_WORDS) and not painted(ID.SPLIT_NEW, ADDED_WORDS), "a rewritten line has no marked words")


test(body)
