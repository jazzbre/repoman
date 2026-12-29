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
    prompt = ("The authenticity of host 'example.org (192.0.2.1)' can't be established.\n"
              "ED25519 key fingerprint is: SHA256:0123456789012345678901234567890123456789012\n"
              "Are you sure you want to continue connecting (yes/no/[fingerprint])? ")
    for button, expected in [("Cancel", b""), ("Trust Host", b"yes\n")]:
        helper = dict(environment, REPOMAN_ASKPASS_KEYS="[]", REPOMAN_TEST_HOST_BUTTON=button)
        result = subprocess.run([binary.resolve(), prompt], env=helper, stdout=subprocess.PIPE, timeout=15)
        assert result.stdout == expected and (result.returncode == 0) == bool(expected)
    key = home / "test identity"
    key.write_text("fixture")
    key.chmod(0o644)
    environment["REPOMAN_TEST_KEY"] = str(key)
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
    assert key.stat().st_mode & 0o777 == 0o600
    subject = subprocess.check_output(["git", "log", "-1", "--format=%s"], cwd=git, env=environment)
    run("git", "show-ref", "--verify", "--quiet", "refs/heads/mac-smoke", cwd=git)
    assert subject.strip() == b"Mac smoke commit"
    assert not subprocess.check_output(["git", "status", "--porcelain"], cwd=git, env=environment)
    assert not subprocess.check_output(["svn", "status"], cwd=svn, env=environment)
    assert b"Mac SVN commit" in subprocess.check_output(
        ["svn", "log", "-l", "1", server.as_uri()], env=environment
    )
