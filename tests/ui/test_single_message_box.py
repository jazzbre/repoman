from harness import *


def body():
    git_repository(git, {"a.txt": "a\n"})
    write(git / "a.txt", "b\n")
    g("add", "a.txt")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 1)

    set_text(control(ID.MESSAGE), "Subject")
    set_text(control(ID.DESCRIPTION), "Body line")
    command(ID.SINGLE_MESSAGE_BOX)
    wait(lambda: not visible(ID.MESSAGE) and label(ID.DESCRIPTION) == "Subject\r\n\r\nBody line", f"draft merged, {label(ID.DESCRIPTION)!r}")
    wait(lambda: saved_library().get("commit", {}).get("single_message_box") is True, "setting saved")
    assert menu_checked(ID.SINGLE_MESSAGE_BOX)
    shot(main, "single-message-box.png", [ID.DESCRIPTION, ID.COMMIT])

    set_text(control(ID.DESCRIPTION), "A\r\n\r\nB")
    command(ID.SINGLE_MESSAGE_BOX)
    wait(lambda: visible(ID.MESSAGE) and label(ID.MESSAGE) == "A" and label(ID.DESCRIPTION) == "B", "draft split back")
    command(ID.SINGLE_MESSAGE_BOX)
    wait(lambda: label(ID.DESCRIPTION) == "A\r\n\r\nB", "merged again")

    set_text(control(ID.DESCRIPTION), "New subject\r\n\r\nNew body\r\nline 2")
    wait(lambda: enable(ID.COMMIT), "commit enabled from the single box")
    command(ID.COMMIT)
    wait(lambda: g("log", "-1", "--format=%B") == "New subject\n\nNew body\nline 2", "message committed")
    wait(lambda: label(ID.DESCRIPTION) == "", "box cleared")

    set_text(control(ID.DESCRIPTION), "")
    wait(lambda: not enable(ID.COMMIT), "empty box disables commit")


test(body)
