from harness import *


def body():
    git_repository(git)
    run("svnadmin", "create", str(store))
    run("svn", "checkout", store.as_uri(), str(svn))
    workspaces(("Tools", [git, svn]))
    env["PATH"] = str(tools)
    start_at()
    for index, guidance in enumerate(("Install Git for Windows", "Install the Subversion command-line tools")):
        choose(ID.REPOSITORIES, index)
        wait(lambda: guidance in status() and label(ID.REFRESH) == "Retry", guidance)
        press(ID.REFRESH)
        wait(lambda: guidance in diff_text() and enable(ID.REFRESH), "retry without a client")


test(body)
