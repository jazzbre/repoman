from harness import *


def other(*args):
    return run("git", *args, cwd=fixture / "other")


def fast_forward_entry(branch_name):
    menu = branch_menu(branch_name)
    _, handle, entries = menu
    entry = entries.get(MENU.FastForward)
    enabled = entry is not None and not (u.GetMenuState(handle, MENU.FastForward, 0) & 3)
    return menu, entry and entry[1], enabled


def body():
    remote = fixture / "remote.git"
    run("git", "init", "-q", "--bare", str(remote))
    git_repository(git, {"a.txt": "1\n"})
    g("remote", "add", "origin", str(remote))
    g("push", "-qu", "origin", "main")
    g("branch", "develop")
    g("branch", "diverged")
    g("push", "-qu", "origin", "develop", "diverged")
    run("git", "clone", "-q", str(remote), str(fixture / "other"))
    for branch_name, commits in [("develop", 3), ("diverged", 1), ("main", 2)]:
        other("switch", "-q", branch_name)
        for number in range(commits):
            git_commit(fixture / "other", f"{branch_name} {number}", {f"{branch_name}{number}.txt": "x\n"})
        other("push", "-q", "origin", branch_name)
    g("switch", "-q", "diverged")
    git_commit(git, "local diverged work", {"local.txt": "mine\n"})
    g("switch", "-q", "main")
    g("fetch", "-q", "origin")
    write(git / "a.txt", "dirty\n")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()
    time.sleep(1)
    shot(main, "fast-forward-references-before.png", [ID.REFS])

    menu, text_of_entry, enabled = fast_forward_entry("develop")
    assert text_of_entry == "Fast-Forward develop to origin/develop" and enabled, text_of_entry
    click(menu, MENU.FastForward)
    wait(lambda: g("rev-parse", "develop") == g("rev-parse", "origin/develop"), "develop fast-forwarded")
    settled()
    assert g("branch", "--show-current") == "main" and (git / "a.txt").read_text() == "dirty\n"

    menu, text_of_entry, enabled = fast_forward_entry("diverged")
    assert text_of_entry.startswith("Can't Fast-Forward: diverged has diverged") and not enabled, text_of_entry
    dismiss_menu()

    menu, text_of_entry, enabled = fast_forward_entry("main")
    assert text_of_entry == "Fast-Forward to origin/main" and enabled, text_of_entry
    click(menu, MENU.FastForward)
    wait(lambda: g("rev-parse", "main") == g("rev-parse", "origin/main"), "main fast-forwarded")
    settled()
    assert (git / "a.txt").read_text() == "dirty\n" and (git / "main1.txt").exists()

    menu, text_of_entry, enabled = fast_forward_entry("develop")
    assert text_of_entry is None, text_of_entry
    dismiss_menu()
    filter_references("")
    time.sleep(1)
    shot(main, "fast-forward-references-after.png", [ID.REFS])


test(body)
