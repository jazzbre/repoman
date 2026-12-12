from harness import *

second = fixture / "second"


def expect_rows(expected, description):
    wait(lambda: reference_rows() == expected, f"{description}: {expected} rows (now {reference_rows()})")


def make_repository(folder):
    git_repository(folder, {"a.txt": "1\n"})
    for branch_name in ["zeta", "bug/render-crash", "bug/fix-a", "feature/build", "feature/asm/ik", "feature/aicover"]:
        run("git", "branch", branch_name, cwd=folder)


def body():
    remote = fixture / "remote.git"
    run("git", "init", "-q", "--bare", str(remote))
    make_repository(git)
    g("remote", "add", "origin", str(remote))
    g("push", "-q", "origin", "feature/asm/ik", "main")
    make_repository(second)
    run("git", "switch", "-q", "bug/fix-a", cwd=second)
    workspaces(("Tests", [git, second]))
    start_at(git)
    settled()
    expect_rows(10, "collapsed folders")
    shot(main, "reference-tree-collapsed.png", [ID.REFS])
    key_on_row(1, VK.RIGHT)
    expect_rows(12, "bug expanded")
    key_on_row(4, VK.RIGHT)
    expect_rows(15, "feature expanded")
    key_on_row(5, VK.RETURN)
    expect_rows(16, "feature/asm expanded")
    key_on_row(12, VK.RIGHT)
    expect_rows(18, "origin expanded")
    key_on_row(13, VK.RIGHT)
    expect_rows(19, "origin/feature expanded")
    shot(main, "reference-tree-expanded.png", [ID.REFS])
    key_on_row(1, VK.LEFT)
    expect_rows(17, "bug collapsed")
    key_on_row(1, VK.LEFT)
    expect_rows(17, "left on a collapsed folder does nothing")

    choose(ID.REPOSITORIES, 1)
    ready(second.name)
    settled()
    expect_rows(11, "second repository opens the folder of its current branch only")
    choose(ID.REPOSITORIES, 0)
    ready(git.name)
    settled()
    expect_rows(17, "first repository keeps its folders")

    set_text(control(ID.REF_FILTER), "ik")
    expect_rows(12, "filter expands every folder")
    shot(main, "reference-tree-filtered.png", [ID.REFS])
    focus_row(3)
    wait(lambda: selected_row(ID.REFS) == 3, "leaf selected")
    settled()
    entries = labels(menu_at(ID.REFS))
    assert any("feature/asm/ik" in name for name in entries.values()), entries
    dismiss_menu()
    set_text(control(ID.REF_FILTER), "")
    expect_rows(17, "clearing the filter restores collapsed folders")


test(body)
