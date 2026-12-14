from harness import *


def body():
    source = git_repository(fixture / "source", {"file.txt": "initial\n"}, branch="master")
    git_repository(git)
    g("-c", "protocol.file.allow=always", "submodule", "add", "-q", str(source), "common")
    module = git / "common"
    g("switch", "-qc", "feature", cwd=module)
    git_commit(source, "update", {"file.txt": "updated\n"})
    g("fetch", "-q", cwd=module)
    g("fetch", "-q", "--no-write-fetch-head", ".", "refs/remotes/origin/master:refs/heads/master", cwd=module)
    g("switch", "-q", "master", cwd=module)
    g("worktree", "add", "-q", str(fixture / "linked"), "feature", cwd=module)
    workspaces(("Tests", [module]))
    start_at(module)
    filter_references("linked  feature")
    wait(lambda: reference_rows() == 6, "five groups and the linked checkout")
    filter_references("common  master")
    wait(lambda: reference_rows() == 5, "no duplicate worktree for the submodule")


test(body)
