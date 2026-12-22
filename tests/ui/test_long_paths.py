from harness import *

env.update(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow", GIT_CONFIG_VALUE_0="always")

LONG_FOLDER = "/".join(["a_folder_name_of_thirty_letters"] * 7)
MESH, FRESH = f"{LONG_FOLDER}/crossing.mesh", f"{LONG_FOLDER}/fresh.mesh"
assets, source, copy = fixture / "assets", fixture / "source", fixture / "copy"


def long_repository(folder):
    git_repository(folder)
    g("config", "core.longpaths", "true", cwd=folder)
    git_commit(folder, "meshes", {MESH: "first\n"})


def clone_without_long_path_settings():
    run("git", "clone", "-q", str(source), str(fixture / "plain"), check=False)
    assert not (fixture / "plain" / MESH).exists(), "Git on its own can't create this path"
    command(ID.ADD_FROM_URL)
    box = dialog("Add from URL")
    set_text(child(box, 301), str(source))
    set_text(child(box, ID.CHECKOUT_PARENT), str(fixture))
    set_text(child(box, ID.CHECKOUT_FOLDER), copy.name)
    answer(box)
    ready(copy.name, 0)
    assert len(str(copy / MESH)) > 260 and (copy / MESH).read_text() == "first\n"
    assert g("status", "--porcelain", cwd=copy) == "", "Git outside repoman sees a clean clone"


def update_submodule():
    assert not (copy / "assets" / MESH).exists()
    filter_references("assets")
    focus_row(reference_rows() - 1)
    click(menu_at(ID.REFS), MENU.UpdateSubmodule)
    wait(lambda: (copy / "assets" / MESH).exists(), "submodule with long paths checked out")
    ready(copy.name, 0)


def work_in_a_repository_without_the_setting():
    g("config", "--unset", "core.longpaths", cwd=copy)
    write(copy / MESH, "second\n")
    write(copy / FRESH, "new\n")
    command(ID.REFRESH)
    ready(copy.name, 2)
    command(ID.LOCAL_PAGE)
    wait(lambda: visible(ID.CHANGES), "local changes shown")
    select(paths().index(MESH))
    unified_diff()
    wait(lambda: "+second" in diff_text() and "-first" in diff_text(), "diff of a long path")
    shot(main, "long-paths.png")
    command(ID.PREPARE)
    wait(lambda: count(ID.STAGED) == 1 and enable(ID.REFRESH), "long path staged")
    assert g("-c", "core.longpaths=true", "diff", "--cached", "--name-only", cwd=copy) == MESH


def body():
    for folder in (assets, source):
        long_repository(folder)
    g("-c", "core.longpaths=true", "submodule", "add", "-q", str(assets), "assets", cwd=source)
    g("commit", "-qm", "submodule", cwd=source)
    workspaces(("Tests", []))
    start_at()
    wait(lambda: menu_enabled(ID.ADD_FROM_URL), "Add from URL enabled")
    clone_without_long_path_settings()
    update_submodule()
    work_in_a_repository_without_the_setting()


test(body)
