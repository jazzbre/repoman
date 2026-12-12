from harness import *


def git_status():
    return sorted(g("status", "--porcelain", "-uall").splitlines())


def raw_git_status():
    output = subprocess.run(["git", "status", "--porcelain", "-uall"], cwd=git, env=env, capture_output=True, text=True).stdout
    return sorted(output.splitlines())


def notice_contains(fragment):
    return lambda: fragment in status()


def drop_on_changes(path):
    drop_files(control(ID.CHANGES), (60, 120), path)


def reset_clean():
    g("reset", "-q", "--hard")
    g("clean", "-qfd")


def body():
    git_repository(git)
    g("config", "core.autocrlf", "false")
    write(git / "a.txt", "one\ntwo\nthree\n")
    (git / "image.bin").write_bytes(bytes(range(256)))
    git_commit(git, "first")
    write(git / "a.txt", "one\nTWO\nthree\n")
    (git / "image.bin").write_bytes(bytes(range(255, -1, -1)))
    write(git / "staged.txt", "staged file\n")
    g("add", "staged.txt")
    write(git / "new.txt", "brand new\n")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()

    select_all(ID.CHANGES)
    menu = menu_at(ID.CHANGES)
    names = labels(menu)
    assert names.get(MENU.SavePatch) == "Save as Patch…" and names.get(MENU.CopyPatch) == "Copy as Patch" and names.get(MENU.ApplyPatch) == "Apply Patch…", names
    shot(menu[0], "patch-file-menu.png")
    click(menu, MENU.CopyPatch)
    wait(notice_contains("Copied the patch"), "copy patch")
    copied = clipboard()
    assert "diff --git a/a.txt b/a.txt" in copied and "GIT binary patch" in copied and "+brand new" in copied and "staged.txt" not in copied, copied

    unstaged_patch = fixture / "unstaged.patch"
    click(menu_at(ID.CHANGES), MENU.SavePatch)
    file_dialog("Save as patch", unstaged_patch)
    wait(notice_contains("Saved the patch"), "save patch")
    assert unstaged_patch.read_bytes().decode() == copied, "saved file matches clipboard"

    select_all(ID.STAGED)
    staged_patch = fixture / "staged.patch"
    click(menu_at(ID.STAGED), MENU.SavePatch)
    file_dialog("Save as patch", staged_patch)
    wait(notice_contains("Saved the patch"), "save staged patch")
    assert "+staged file" in staged_patch.read_text() and "a.txt" not in staged_patch.read_text()
    combined = fixture / "combined.patch"
    combined.write_bytes(unstaged_patch.read_bytes() + staged_patch.read_bytes())

    reset_clean()
    settled()
    command(ID.REFRESH)
    wait(lambda: count(ID.CHANGES) == 0 and count(ID.STAGED) == 0, "clean list")
    settled()
    menu = menu_at(ID.CHANGES, mouse=True)
    assert list(menu[2]) == [MENU.ApplyPatch, MENU.PastePatch], menu[2]
    click(menu, MENU.ApplyPatch)
    file_dialog("Apply patch", combined)
    box = wait(lambda: next((h for h, _ in windows() if h != main.handle and child(h, 6) and child(h, 7)), None), "apply confirmation")
    shot(box, "patch-confirm.png")
    post(box, 0x111, IDYES, 0)
    wait(notice_contains("Applied the patch."), "plain apply")
    settled()
    assert raw_git_status() == sorted([" M a.txt", " M image.bin", "?? new.txt", "?? staged.txt"]), raw_git_status()
    assert (git / "image.bin").read_bytes() == bytes(range(255, -1, -1))

    reset_clean()
    git_commit(git, "local edit", {"a.txt": "one\nlocal two\nthree\n"})
    command(ID.REFRESH)
    settled()
    drop_on_changes(combined)
    confirm(answer=IDYES)
    wait(notice_contains("with conflicts"), "3-way conflict")
    settled()
    assert "UU a.txt" in raw_git_status() and "A  new.txt" in raw_git_status(), raw_git_status()
    assert "<<<<<<< ours" in (git / "a.txt").read_text()
    shot(main, "patch-conflict.png")

    reset_clean()
    write(git / "a.txt", "zero\none\nlocal two\nthree\n")
    command(ID.REFRESH)
    settled()
    drop_on_changes(combined)
    confirm(answer=IDYES)
    wait(notice_contains("Stage or stash them first"), "blocked by unstaged changes")
    assert raw_git_status() == [" M a.txt"], raw_git_status()

    not_a_patch = fixture / "notes.txt"
    write(not_a_patch, "just some text\n")
    drop_on_changes(not_a_patch)
    wait(notice_contains("does not contain a patch"), "reject a non-patch")

    g("checkout", "-q", "--", ".")
    command(ID.HISTORY_PAGE_BUTTON)
    settled()
    wait(lambda: count(ID.HISTORY_LIST) == 2, "history rows")
    select(1, ID.HISTORY_LIST)
    settled()
    menu = menu_at(ID.HISTORY_LIST)
    assert {MENU.SavePatch, MENU.CopyPatch, MENU.CopyRevision} <= set(menu[2]), menu[2]
    commit_patch = fixture / "first.patch"
    click(menu, MENU.SavePatch)
    file_dialog("Save as patch", commit_patch)
    wait(notice_contains("Saved the patch"), "save commit patch")
    saved = commit_patch.read_text()
    assert saved.startswith("From ") and "Subject: [PATCH] first" in saved and "+one" in saved, saved[:300]
    assert selected_row(ID.HISTORY_LIST) == 1, "right-clicked commit selected"


test(body)
