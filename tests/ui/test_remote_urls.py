from harness import *

FIELD = ID.FIRST_FIELD_ID
URL, PUSH_URL = FIELD + 1, FIELD + 2


def bare(name):
    folder = fixture / name
    run("git", "init", "-q", "--bare", str(folder))
    return folder


def tags_need_a_remote():
    g("tag", "v1")
    command(ID.REFRESH)
    filter_references("v1")
    time.sleep(0.5)
    focus_row(2)
    click(menu_at(ID.REFS), MENU.PushTags)
    answer(dialog("Add remote"), IDCANCEL)


def remote_urls():
    first, second, push_target = bare("first.git"), bare("second.git"), bare("push.git")
    box = edit_url("Edit Remote URL…", "Add remote")
    set_text(child(box, FIELD + 1), str(first))
    answer(box)
    wait(lambda: read("remote") == "origin", "remote added when there was none")
    settled()
    g("push", "-q", "-u", "origin", "main")
    g("remote", "add", "backup", str(second))
    shot(popup() or menu_at(ID.SIDEBAR_TITLE, mouse=True)[0], "edit-urls-repository-menu.png")
    dismiss_menu()
    box = edit_url("Edit Remote URL…", "Edit remote URL")
    assert text(child(box, URL)) == str(first) and not child(box, PUSH_URL), "only the URL without a separate push URL"
    set_text(child(box, URL), str(second))
    answer(box)
    wait(lambda: read("remote", "get-url", "origin") == str(second), "URL of the tracked remote changed")
    settled()
    g("remote", "set-url", "--push", "origin", str(push_target))
    box = edit_url("Edit Remote URL…", "Edit remote URL")
    assert (text(child(box, URL)), text(child(box, PUSH_URL))) == (str(second), str(push_target))
    shot(box, "edit-urls-remote.png")
    set_text(child(box, URL), str(first))
    set_text(child(box, PUSH_URL), "")
    answer(box)
    wait(lambda: read("remote", "-v").splitlines()[2:] == [f"origin\t{first} (fetch)", f"origin\t{first} (push)"], "push URL cleared")
    settled()


def body():
    git_repository(git, {"a.txt": "a\n"})
    g("config", "user.name", "Test")
    g("config", "user.email", "test@example.invalid")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)
    command(ID.HISTORY_PAGE_BUTTON)
    settled()
    tags_need_a_remote()
    remote_urls()


test(body)
