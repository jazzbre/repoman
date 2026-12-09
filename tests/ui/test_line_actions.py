from harness import *

original = [f"line {index}" for index in range(1, 41)]
edited = list(original)
edited[2] = "changed 3"
edited[16] = "changed 17"
edited.insert(30, "added after 30")


def confirm_with_text():
    box = wait(lambda: next((hwnd for hwnd, caption in windows() if caption == "RepoMan" and hwnd != main.handle), None), "confirmation")
    prompt = " ".join(title(hwnd) for hwnd in descendants(box))
    answer(box, IDYES)
    return prompt


def show_repository(root):
    library.write_text(json.dumps({"workspaces": [{"name": "W", "repositories": [{"kind": "Svn" if (root / ".svn").exists() else "Git", "root": str(root)}]}]}), encoding="utf8")
    session.write_text(json.dumps({"active_workspace": "W", "active_repositories": {"W": str(root)}}), encoding="utf8")
    start_at(root)
    unified_diff()
    select(0)


def git_lines():
    repository = git_repository(fixture / "Lines")
    (repository / "file.txt").write_bytes(("\r\n".join(original) + "\r\n").encode())
    git_commit(repository, "base")
    (repository / "file.txt").write_bytes(("\r\n".join(edited) + "\r\n").encode())
    show_repository(repository)
    wait(lambda: "+changed 17" in diff_lines(), "unstaged diff shown")
    assert not visible(MENU.PrimaryLines) and not visible(MENU.DiscardLines), "buttons hidden before any target"

    first = line_of("-line 3")
    select_lines(first, first + 1)
    wait(lambda: visible(MENU.PrimaryLines) and visible(MENU.DiscardLines), "Stage and Discard shown for the selected lines")
    assert label(MENU.PrimaryLines) == "Stage" and label(MENU.DiscardLines) == "Discard…"
    shot(main, "line-actions-unified.png", [ID.DIFF])
    press(MENU.PrimaryLines)
    wait(lambda: "+changed 3" in g("diff", "--cached", cwd=repository) and "changed 3" not in g("diff", cwd=repository), "first block staged")
    assert "changed 17" not in g("diff", "--cached", cwd=repository) and "added after 30" not in g("diff", "--cached", cwd=repository)
    staged_bytes = subprocess.run(["git", "show", ":file.txt"], cwd=repository, env=env, capture_output=True).stdout
    assert staged_bytes.count(b"\r\n") == 40 and b"changed 3\r\n" in staged_bytes, "CRLF kept in the index"

    wait(lambda: "+changed 3" not in diff_lines() and "+added after 30" in diff_lines(), "diff refreshed after staging")
    last = line_of("+added after 30")
    select_lines(last, last)
    press(MENU.DiscardLines)
    assert "file.txt" in confirm_with_text()
    wait(lambda: b"added after 30" not in (repository / "file.txt").read_bytes(), "added line discarded")
    content = (repository / "file.txt").read_bytes()
    assert b"changed 17" in content and b"changed 3" in content and content.count(b"\r\n") == 40, content

    wait(lambda: "+added after 30" not in diff_lines() and "+changed 17" in diff_lines(), "diff refreshed after discard")
    diff_menu_at_line(line_of("+changed 17"))
    dismiss_menu()
    command(MENU.PrimaryLines)
    wait(lambda: "+changed 17" in g("diff", "--cached", cwd=repository), "block under the pointer staged from the context menu")
    assert g("diff", cwd=repository) == ""

    select(0, ID.STAGED)
    wait(lambda: "+changed 3" in diff_lines() and "+changed 17" in diff_lines(), "staged diff shown")
    target = line_of("+changed 17")
    select_lines(target - 1, target)
    wait(lambda: visible(MENU.PrimaryLines) and label(MENU.PrimaryLines) == "Unstage" and not visible(MENU.DiscardLines), "only Unstage for staged diffs")
    press(MENU.PrimaryLines)
    wait(lambda: "changed 17" not in g("diff", "--cached", cwd=repository) and "+changed 17" in g("diff", cwd=repository), "block unstaged")
    assert "+changed 3" in g("diff", "--cached", cwd=repository)

    command(ID.DIFF_MODE)
    select(0)
    wait(lambda: visible(ID.SPLIT_NEW) and count(ID.SPLIT_NEW) > 3, "split diff shown")
    split = control(ID.SPLIT_NEW)
    send(main, 0x28, split, 1)
    send(split, 0x100, VK.HOME, 1)
    send(split, 0x101, VK.HOME, 0xC0000001)
    for row in range(count(ID.SPLIT_NEW)):
        wait(lambda: selected_row(ID.SPLIT_NEW) == row, "split row selected")
        if visible(MENU.PrimaryLines):
            break
        send(split, 0x100, VK.DOWN, 1)
        send(split, 0x101, VK.DOWN, 0xC0000001)
    wait(lambda: visible(MENU.PrimaryLines) and visible(MENU.DiscardLines), "buttons on the split row")
    shot(main, "line-actions-split.png", [ID.SPLIT_OLD, ID.SPLIT_NEW])
    press(MENU.PrimaryLines)
    wait(lambda: "+changed 17" in g("diff", "--cached", cwd=repository) and g("diff", cwd=repository) == "", "split row staged")
    command(ID.DIFF_MODE)
    close()


def svn_lines():
    checkout = svn_repository(fixture / "Working")
    (checkout / "notes.txt").write_bytes(("\n".join(original) + "\n").encode())
    s("add", "-q", "notes.txt", cwd=checkout)
    s("commit", "-q", "-m", "base", cwd=checkout)
    (checkout / "notes.txt").write_bytes(("\n".join(edited) + "\n").encode())
    show_repository(checkout)
    wait(lambda: "+changed 17" in diff_lines(), "SVN diff shown")
    target = line_of("+changed 17")
    select_lines(target - 1, target)
    wait(lambda: visible(MENU.DiscardLines) and not visible(MENU.PrimaryLines), "only Discard for SVN")
    press(MENU.DiscardLines)
    confirm_with_text()
    wait(lambda: b"changed 17" not in (checkout / "notes.txt").read_bytes(), "SVN block discarded")
    content = (checkout / "notes.txt").read_bytes()
    assert b"changed 3" in content and b"added after 30" in content and b"line 17" in content, content
    assert not list(checkout.glob("*.rej")), "no reject files"


def body():
    git_lines()
    svn_lines()


test(body)
