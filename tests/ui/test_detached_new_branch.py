from harness import *

NAME, CHECKOUT = ID.FIRST_FIELD_ID + 1, ID.FIRST_FIELD_ID + 2


def body():
    git_commit(git_repository(git), "first", {"a.txt": "a\n"})
    head = git_commit(git, "second", {"a.txt": "b\n"})
    g("switch", "-q", "--detach")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()

    box = open_dialog(ID.NEW_BRANCH, "New branch")
    set_text(child(box, NAME), "from-detached")
    set_checked(box, CHECKOUT, True)
    time.sleep(0.3)
    shot(box, "new-branch-detached.png")
    answer(box)
    wait(lambda: g("branch", "--show-current") == "from-detached", "branch created and checked out")
    assert g("rev-parse", "HEAD") == head


test(body)
