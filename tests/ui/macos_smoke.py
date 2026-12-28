"""Exercise AppKit controls with isolated Git and SVN repositories."""
import os
from pathlib import Path
import subprocess
import tempfile

root = Path(__file__).resolve().parents[2]
scratch = root / ".temp"
scratch.mkdir(exist_ok=True)
environment = dict(os.environ, REPOMAN_MACOS_UI_TEST="1", TMPDIR=str(scratch))
subprocess.run(["cargo", "build", "--locked"], cwd=root, env=environment, check=True)
binary = Path(environment.get("CARGO_TARGET_DIR", root / "target")) / "debug/repoman"

with tempfile.TemporaryDirectory(dir=scratch) as directory:
    home = Path(directory)
    environment.update(HOME=directory, GIT_CONFIG_NOSYSTEM="1")
    git = home / "git-project"
    svn = home / "svn-project"
    server = home / "server"

    def run(*command, cwd=home):
        subprocess.run(command, cwd=cwd, env=environment, check=True, timeout=90)

    run("git", "init", "-q", git)
    run("git", "config", "user.email", "test@example.org", cwd=git)
    run("git", "config", "user.name", "UI test", cwd=git)
    run("svnadmin", "create", server)
    run("svn", "checkout", "-q", server.as_uri(), svn)
    for folder, provider in [(git, "git"), (svn, "svn")]:
        path = folder / "café file.txt"
        path.write_text("before\n")
        run(provider, "add", path.name, cwd=folder)
        run(provider, "commit", "-qm", "Initial", cwd=folder)
        path.write_text("after\n" + "".join(f"line {index}\n" for index in range(600)))
    hook = git / ".git/hooks/pre-commit"
    hook.write_text("#!/bin/sh\nsleep 2\n")
    hook.chmod(0o755)
    run(binary.resolve(), git, svn)
    subject = subprocess.check_output(["git", "log", "-1", "--format=%s"], cwd=git, env=environment)
    run("git", "show-ref", "--verify", "--quiet", "refs/heads/mac-smoke", cwd=git)
    assert subject.strip() == b"Mac smoke commit"
    assert not subprocess.check_output(["git", "status", "--porcelain"], cwd=git, env=environment)
    assert not subprocess.check_output(["svn", "status"], cwd=svn, env=environment)
    assert b"Mac SVN commit" in subprocess.check_output(
        ["svn", "log", "-l", "1", server.as_uri()], env=environment
    )
