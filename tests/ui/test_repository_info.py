from harness import *

DETAILS_TEXT, COPY_ALL = 301, 311


def info_lines(box):
    return text(child(box, DETAILS_TEXT)).replace("\r", "").split("\n")


def copy_all_and_close(box):
    post(box, 0x111, COPY_ALL, 0)
    wait(lambda: clipboard().replace("\r", "") == "\n".join(info_lines(box)), "info copied")
    answer(box, IDCANCEL)


def opens_terminal(executable, folder, arguments):
    settled()
    click(menu_at(ID.SIDEBAR_TITLE, mouse=True), MENU.OpenTerminal)
    report = executable.with_suffix(".txt")
    expected = f"{folder}\n{arguments}"
    wait(lambda: report.exists() and report.read_text(encoding="utf-8") == expected, f"{executable.name} opened in {folder}")
    wait(lambda: "Opened a terminal." in status(), "terminal reported")


def git_body():
    terminal = build_tool("terminal_probe.rs", "wt")
    repository = git_repository(git, {"a.txt": "a\n"})
    origin = fixture / "origin.git"
    run("git", "init", "-q", "--bare", str(origin))
    g("remote", "add", "origin", str(origin))
    g("push", "-q", "-u", "origin", "main")
    g("config", "user.name", "Info Tester")
    g("config", "user.email", "info@example.com")
    workspaces(("Tests", [repository]))
    start_at(repository)
    ready(repository.name, 0)

    wait(lambda: menu_enabled(ID.REPOSITORY_INFO), "repository info in the menu")
    command(ID.REPOSITORY_INFO)
    box = dialog("Repository info · " + repository.name)
    wait(lambda: "Branch: main" in info_lines(box), "info shown")
    lines = info_lines(box)
    for expected in [f"Path: {repository}", "Type: Git", "Upstream: origin/main (0 ahead, 0 behind)", f"Remote origin: {origin}", "Commit author: Info Tester <info@example.com>"]:
        assert expected in lines, (expected, lines)
    shot(box, "repository-info-git.png")
    copy_all_and_close(box)

    menu = menu_at(ID.SIDEBAR_TITLE, mouse=True)
    assert labels(menu)[MENU.RepositoryInfo] == "Repository Info…" and labels(menu)[MENU.Reveal] == "Show in File Explorer", labels(menu)
    shot(popup(), "repository-menu.png")
    click(menu, MENU.CopyFullPath)
    wait(lambda: clipboard() == str(repository), f"repository path copied, {clipboard()!r}")
    settled()
    menu = menu_at(ID.SIDEBAR_TITLE, mouse=True)
    click(menu, MENU.RepositoryInfo)
    box = dialog("Repository info · " + repository.name)
    wait(lambda: "Branch: main" in info_lines(box), "info shown from the sidebar title")
    answer(box, IDCANCEL)
    opens_terminal(terminal, repository, "-d .")
    close()


def svn_body():
    repository = svn_repository(files={"a.txt": "base\n"})
    run("svn", "update", "-q", cwd=repository)
    command_prompt = (tools / "wt.exe").rename(tools / "prompt.exe")
    env["COMSPEC"] = str(command_prompt)
    env["PATH"] = os.pathsep.join(folder for folder in env["PATH"].split(os.pathsep) if not os.path.lexists(os.path.join(folder, "wt.exe")))
    workspaces(("S", [repository]))
    start_at(repository)
    ready(repository.name, 0)
    command(ID.REPOSITORY_INFO)
    box = dialog("Repository info · " + repository.name)
    wait(lambda: any(line.startswith("Repository UUID: ") for line in info_lines(box)), "svn info shown")
    lines = info_lines(box)
    for expected in ["Type: SVN", f"Name: {repository.name}", f"URL: {store.as_uri()}", "Revision: 1", "Last changed revision: 1"]:
        assert expected in lines, (expected, lines)
    shot(box, "repository-info-svn.png")
    copy_all_and_close(box)
    opens_terminal(command_prompt, repository, "")


def body():
    git_body()
    svn_body()


test(body)
