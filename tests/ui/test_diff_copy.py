from harness import *

CRLF = "\r\n"


def copied(id, command_id, expected):
    set_clipboard("sentinel")
    context_command(id, command_id)
    wait(lambda: clipboard() != "sentinel", f"clipboard changed by {command_id} on {id}")
    assert clipboard() == expected, f"{id}/{command_id}: {clipboard()!r} != {expected!r}"


def select_text(start, end):
    send(control(ID.DIFF), 0xB1, start, end)


def body():
    repository = git_repository(fixture / "Copy", {"file.txt": "line 1\nline 2\nline 3\nline 4\nline 5\n"}, "init")
    write(repository / "file.txt", "line 1\nNEW 2\nNEW 3\nline 4\nline 5\n")
    workspaces(("W", [repository]))
    start_at(repository)
    select(0)
    wait(lambda: "file.txt" in label(ID.DIFF_LABEL), "diff loaded")
    if not visible(ID.SPLIT_NEW):
        command(ID.DIFF_MODE)
    wait(lambda: visible(ID.SPLIT_NEW) and count(ID.SPLIT_NEW) > 0, "split view")

    context_command(ID.SPLIT_NEW, MENU.SelectAllLines)
    wait(lambda: selected_count(ID.SPLIT_NEW) == count(ID.SPLIT_NEW), "split rows selected")
    copied(ID.SPLIT_NEW, MENU.CopyLines, CRLF.join(["line 1", "NEW 2", "NEW 3", "line 4", "line 5"]))
    copied(ID.SPLIT_NEW, MENU.CopyLinesAsDiff, CRLF.join(["@@ -1,5 +1,5 @@", " line 1", "-line 2", "-line 3", "+NEW 2", "+NEW 3", " line 4", " line 5"]))
    context_command(ID.SPLIT_OLD, MENU.SelectAllLines)
    copied(ID.SPLIT_OLD, MENU.CopyLines, CRLF.join(["line 1", "line 2", "line 3", "line 4", "line 5"]))

    command(ID.DIFF_MODE)
    wait(lambda: visible(ID.DIFF) and not visible(ID.SPLIT_NEW), "unified view")
    wait(lambda: "+NEW 3" in diff_text(), "unified diff rendered")
    shown = diff_text()
    start = shown.index("+NEW 2")
    select_text(start, start + len("+NEW 2"))
    copied(ID.DIFF, MENU.CopyLines, "NEW 2")
    select_text(start + 2, start + 4)
    copied(ID.DIFF, MENU.CopyLines, "EW")
    select_text(shown.index("-line 2") + 3, shown.index("+NEW 3") + 3)
    copied(ID.DIFF, MENU.CopyLines, CRLF.join(["line 2", "line 3", "NEW 2", "NEW 3"]))
    copied(ID.DIFF, MENU.CopyLinesAsDiff, CRLF.join(["-line 2", "-line 3", "+NEW 2", "+NEW 3"]))
    select_text(0, 0)
    set_clipboard("sentinel")
    context_command(ID.DIFF, MENU.CopyLines)
    time.sleep(0.5)
    assert clipboard() == "sentinel", "copy without a selection changed the clipboard"

    git_commit(repository, "change")
    command(ID.HISTORY_PAGE_BUTTON)
    settled()
    command(ID.REFRESH)
    wait(lambda: count(ID.HISTORY_LIST) >= 2, "history loaded")
    select(0, ID.HISTORY_LIST)
    command(ID.TAB_CHANGES)
    wait(lambda: count(ID.REVISION_FILES) >= 1, "revision files")
    select(0, ID.REVISION_FILES)
    wait(lambda: visible(ID.DIFF) and "NEW 2" in diff_text(), "revision diff shown")
    lines = diff_text().split("\n")
    index = next(number for number, line in enumerate(lines) if line.rstrip().endswith("+NEW 2"))
    line_start = send(control(ID.DIFF), 0xBB, index, 0)
    select_text(line_start, line_start + len(lines[index].rstrip("\r")))
    copied(ID.DIFF, MENU.CopyLines, "NEW 2")
    hunk = next(number for number, line in enumerate(lines) if "@@" in line)
    select_text(send(control(ID.DIFF), 0xBB, hunk, 0), send(control(ID.DIFF), 0xBB, index + 1, 0) - 1)
    copied(ID.DIFF, MENU.CopyLines, CRLF.join(["line 1", "line 2", "line 3", "NEW 2"]))
    copied(ID.DIFF, MENU.CopyLinesAsDiff, CRLF.join(["@@ -1,5 +1,5 @@", " line 1", "-line 2", "-line 3", "+NEW 2"]))


test(body)
