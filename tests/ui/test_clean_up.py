import sqlite3

from harness import *


def question_box():
    return wait(lambda: next((hwnd for hwnd, name in windows() if name == "RepoMan" and hwnd != main.handle), None), "clean up question")


def answer_question(expected, button=IDYES):
    box = question_box()
    question = text(child(box, 0xFFFF))
    assert expected in question, question
    answer(box, button)
    return question


def lock_working_copy(folder):
    database = sqlite3.connect(folder / ".svn/wc.db")
    with database:
        database.execute("INSERT INTO WC_LOCK (wc_id, local_dir_relpath, locked_levels) VALUES (1, '', -1)")
    database.close()


def working_copy_locks(folder):
    database = sqlite3.connect(folder / ".svn/wc.db")
    try:
        return database.execute("SELECT COUNT(*) FROM WC_LOCK").fetchone()[0]
    finally:
        database.close()


def git_commit_after_leftover_lock():
    lock = git / ".git/index.lock"
    write(git / "b.txt", "new\n")
    g("add", "b.txt")
    lock.write_text("")
    command(ID.REFRESH)
    ready(git.name, 1)
    set_text(control(ID.MESSAGE), "Add b")
    wait(lambda: enable(ID.COMMIT), "commit enabled")
    command(ID.COMMIT)
    question = answer_question("left a lock file in Git project")
    assert "try again" in question, question
    wait(lambda: g("log", "-1", "--format=%s") == "Add b", "commit retried after the lock was removed")
    assert not lock.exists()


def git_lock_still_in_use():
    lock = git / ".git/index.lock"
    settled()
    with lock.open("w"):
        command(ID.CLEAN_UP)
        answer_question("Remove leftover Git lock files from Git project?")
        wait(lambda: "still uses index.lock" in status(), f"lock in use reported ({status()})")
        assert lock.exists()
    settled()
    command(ID.CLEAN_UP)
    answer_question("Remove leftover Git lock files")
    wait(lambda: "Removed index.lock" in status(), f"lock removed ({status()})")
    assert not lock.exists()


def svn_update_after_cleanup():
    peer = fixture / "peer"
    run("svn", "checkout", "-q", store.as_uri(), str(peer))
    write(peer / "a.txt", "from peer\n")
    run("svn", "commit", "-qm", "peer change", cwd=peer)
    lock_working_copy(svn)
    choose(ID.REPOSITORIES, 1)
    ready(svn.name)
    command(ID.UPDATE)
    question = answer_question("is locked by an SVN command that didn't finish")
    assert "Run svn cleanup on SVN café and try again?" in question, question
    wait(lambda: (svn / "a.txt").read_text() == "from peer\n", "update retried after cleanup")
    assert working_copy_locks(svn) == 0


def body():
    git_repository(git, {"a.txt": "1\n"})
    svn_repository(svn, {"a.txt": "1\n"})
    workspaces(("Tests", [git, svn]))
    start_at(git)
    git_commit_after_leftover_lock()
    git_lock_still_in_use()
    svn_update_after_cleanup()


test(body)
