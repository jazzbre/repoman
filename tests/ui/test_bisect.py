from harness import *


def banner():
    return label(ID.BISECT_LABEL) if visible(ID.BISECT_LABEL) else ""


def head():
    return g("rev-parse", "HEAD")


def shows_subject(subject):
    paragraphs = label(ID.REVISION_SUMMARY).replace("\r", "").split("\n\n")
    return len(paragraphs) > 2 and paragraphs[2].split("\n")[0] == subject


def commit_menu(subject):
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: count(ID.HISTORY_LIST) > 0, "history rows")
    settled()
    for row in range(count(ID.HISTORY_LIST)):
        select(row, ID.HISTORY_LIST)
        try:
            wait(lambda: shows_subject(subject), "summary for " + subject, 1)
        except AssertionError:
            continue
        settled()
        return menu_at(ID.HISTORY_LIST)
    raise AssertionError(f"no history row for {subject}")


def body():
    git_repository(git, {"a.txt": "0\n"}, "c0")
    for index in range(1, 8):
        files = {"a.txt": f"{index}\n"}
        if index == 5:
            files["bug.txt"] = "bug\n"
        git_commit(git, f"c{index}", files)
    first_bad = g("rev-parse", "HEAD~2")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 0)

    menu = commit_menu("c7")
    assert {MENU.BisectGood, MENU.BisectBad} <= set(menu[2]), menu[2]
    click(menu, MENU.BisectBad)
    wait(lambda: "mark a good commit" in banner(), f"waiting for a good commit, banner={banner()!r}")

    click(commit_menu("c0"), MENU.BisectGood)
    wait(lambda: "steps left" in banner() or "step left" in banner(), f"bisect started, banner={banner()!r}")
    wait(lambda: visible(ID.BISECT_GOOD) and visible(ID.BISECT_BAD) and visible(ID.BISECT_SKIP), "banner buttons")
    settled()
    shot(main, "bisect-banner.png")

    for step in range(6):
        if "found" in banner():
            break
        before = head()
        command(ID.BISECT_BAD if (git / "bug.txt").exists() else ID.BISECT_GOOD)
        wait(lambda: head() != before or "found" in banner(), f"bisect step {step}, banner={banner()!r}")
        settled()
    wait(lambda: f"found the first bad commit {first_bad[:8]}" in banner(), f"first bad commit found, banner={banner()!r}")
    wait(lambda: visible(ID.BISECT_RESET) and not visible(ID.BISECT_GOOD), "only Reset remains")
    settled()
    shot(main, "bisect-found.png")

    command(ID.BISECT_RESET)
    wait(lambda: not visible(ID.BISECT_LABEL), "banner hidden after reset")
    assert g("branch", "--show-current") == "main"
    assert not (git / ".git/BISECT_START").exists()


test(body)
