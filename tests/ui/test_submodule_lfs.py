from harness import *

GIT_SETTINGS = {
    "protocol.file.allow": "always",
    "filter.lfs.clean": "git-lfs clean -- %f",
    "filter.lfs.smudge": "git-lfs smudge -- %f",
    "filter.lfs.process": "git-lfs filter-process",
    "filter.lfs.required": "true",
}
env["GIT_CONFIG_COUNT"] = str(len(GIT_SETTINGS))
for index, (name, value) in enumerate(GIT_SETTINGS.items()):
    env[f"GIT_CONFIG_KEY_{index}"] = name
    env[f"GIT_CONFIG_VALUE_{index}"] = value

ASSET_RECORDED = "recorded texture " * 400 + "\n"
ASSET_OLDER = "older texture " * 400 + "\n"


def head(folder):
    return run("git", "rev-parse", "HEAD", cwd=folder)


def lfs_library():
    folder = git_repository(fixture / "assets-source")
    write(folder / ".gitattributes", "*.bin filter=lfs diff=lfs merge=lfs -text\n")
    git_commit(folder, "older", {"texture.bin": ASSET_OLDER})
    git_commit(folder, "recorded", {"texture.bin": ASSET_RECORDED})
    stored = run("git", "show", "HEAD:texture.bin", cwd=folder)
    assert stored.startswith("version https://git-lfs"), stored
    return folder


def body():
    if run("git", "lfs", "version", check=False).find("git-lfs/") < 0:
        raise Skip("git-lfs is not installed")
    source = lfs_library()
    git_repository(git, {"a.txt": "1\n"})
    g("submodule", "add", "-q", source.as_uri(), "assets")
    g("commit", "-qm", "assets")
    recorded = head(git / "assets")
    assert (git / "assets/texture.bin").read_text() == ASSET_RECORDED
    g("checkout", "-q", "HEAD~1", cwd=git / "assets")
    assert (git / "assets/texture.bin").read_text() == ASSET_OLDER
    shutil.rmtree(git / ".git/modules/assets/lfs/objects")
    write(git / "assets/texture.bin", "painted over\n")
    write(git / "assets/scratch/notes.txt", "untracked\n")
    workspaces(("Tests", [git]))
    start_at(git)
    settled()

    click(file_menu("assets"), MENU.Restore)
    confirm("Discard unstaged changes")
    box = wait(lambda: next((hwnd for hwnd, name in windows() if name == "RepoMan" and hwnd != main.handle), None), "submodule question")
    question = text(child(box, 0xFFFF))
    assert "assets: 1 modified, 1 untracked" in question, question
    answer(box, IDYES)
    wait(lambda: head(git / "assets") == recorded, "LFS submodule reset to the recorded commit")
    settled()
    assert (git / "assets/texture.bin").read_text() == ASSET_RECORDED, "texture downloaded from LFS, not left as a pointer"
    assert not (git / "assets/scratch").exists()
    assert run("git", "status", "--porcelain", cwd=git / "assets") == ""


test(body)
