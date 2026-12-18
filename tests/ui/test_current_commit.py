from harness import *

AHEAD = 230


def build_behind_upstream(folder):
    git_repository(folder, {"notes.txt": "start\n"}, "Checked out commit")
    stream = bytearray()
    for number in range(AHEAD):
        subject = f"Upstream entry {number}"
        parent = "from refs/heads/main\n" if number == 0 else ""
        stream.extend(f"commit refs/remotes/origin/main\ncommitter Upstream <upstream@example.invalid> {1900000000 + number} +0000\ndata {len(subject)}\n{subject}\n{parent}\n".encode())
    subprocess.run(["git", "fast-import", "--quiet"], input=bytes(stream), env=env, cwd=folder, check=True)
    g("remote", "add", "origin", str(folder), cwd=folder)
    g("config", "branch.main.remote", "origin", cwd=folder)
    g("config", "branch.main.merge", "refs/heads/main", cwd=folder)
    return folder


def row_background(row):
    bounds = row_rect(row, ID.HISTORY_LIST)
    image = capture(control(ID.HISTORY_LIST))
    return pixel(image, min(bounds.right, image[1]) - 30, (bounds.top + bounds.bottom) // 2 + 4)


def body():
    repository = build_behind_upstream(fixture / "Behind")
    documents = svn_repository(fixture / "Documents", {"readme.txt": "text\n"})
    workspaces(("Tests", [repository, documents]))
    start_at(repository)
    ready(repository.name, 0)

    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) == 200 and visible(ID.LOAD_MORE) and "Upstream entry 229" in label(ID.REVISION_SUMMARY), "first page without HEAD")
    wait(lambda: visible(ID.JUMP_TO_HEAD) and enable(ID.JUMP_TO_HEAD), "Jump to HEAD available")

    press(ID.JUMP_TO_HEAD)
    wait(lambda: count(ID.HISTORY_LIST) == AHEAD + 1 and selected_row(ID.HISTORY_LIST) == AHEAD, "older page loaded and HEAD selected")
    wait(lambda: "Checked out commit" in label(ID.REVISION_SUMMARY), "HEAD commit inspected")
    settled()
    shot(main, "current-commit-selected.png")

    select(AHEAD - 1, ID.HISTORY_LIST)
    wait(lambda: "Upstream entry 0" in label(ID.REVISION_SUMMARY), "neighbour selected")
    send(control(ID.HISTORY_LIST), 0x1013, AHEAD, 0)
    settled()
    head_background = row_background(AHEAD)
    other_background = row_background(AHEAD - 2)
    assert head_background != other_background, f"HEAD row tinted: {head_background} vs {other_background}"
    shot(main, "current-commit.png")

    select(0, ID.HISTORY_LIST)
    wait(lambda: "Upstream entry 229" in label(ID.REVISION_SUMMARY), "back at the top")
    press(ID.JUMP_TO_HEAD)
    wait(lambda: selected_row(ID.HISTORY_LIST) == AHEAD and "Checked out commit" in label(ID.REVISION_SUMMARY), "jump again without reloading")
    assert count(ID.HISTORY_LIST) == AHEAD + 1

    choose(ID.REPOSITORIES, 1)
    ready(documents.name)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) >= 1, "SVN history")
    assert not visible(ID.JUMP_TO_HEAD), "Jump to HEAD is Git only"


test(body)
