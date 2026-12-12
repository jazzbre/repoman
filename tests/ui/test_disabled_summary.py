from harness import *

remote = fixture / "upstream.git"
client = fixture / "client"


def summary_corner():
    image = capture(main.handle)
    area = image[0]
    box = w.RECT()
    u.GetWindowRect(control(ID.REVISION_SUMMARY), c.byref(box))
    return pixel(image, box.right - area.left - 40, box.bottom - area.top - 12)


def body():
    run("git", "init", "-q", "--bare", "-b", "main", str(remote))
    run("git", "clone", "-q", str(remote), str(client))
    for name in ("first", "second"):
        git_commit(client, name, {name + ".txt": name + "\n"})
    g("push", "-q", "-u", "origin", "main", cwd=client)
    git_commit(client, "third", {"third.txt": "third\n"})
    workspaces(("W", [client]))
    start_at(client)
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) >= 3 and visible(ID.REVISION_SUMMARY), "history")
    select(0, ID.HISTORY_LIST)
    wait(lambda: "third" in label(ID.REVISION_SUMMARY), "summary")
    time.sleep(0.4)
    idle_color = summary_corner()
    (remote / "hooks/pre-receive").write_bytes(b"#!/bin/sh\ntouch busy\nwhile test ! -f allow; do sleep 0.1; done\n")
    wait(lambda: enable(ID.PUSH), "push enabled")
    command(ID.PUSH)
    answer(dialog("Push"))
    wait(lambda: (remote / "busy").exists() and not enable(ID.REVISION_SUMMARY), "busy push")
    time.sleep(0.4)
    busy_color = summary_corner()
    shot(main, "disabled-summary.png")
    (remote / "allow").touch()
    wait(lambda: enable(ID.REVISION_SUMMARY) and "Ready" in status(), "ready again")
    assert idle_color == busy_color, f"the busy summary background {busy_color} differs from idle {idle_color}"


test(body)
