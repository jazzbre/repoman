from harness import *


def body():
    git_repository(git, {"file": "original"})
    write(git / "file", "updated")
    g("add", "file")
    workspaces(("Tests", [git]))
    start_at(git)
    ready(git.name, 1)
    settled()
    subject = control(ID.MESSAGE)
    description = control(ID.DESCRIPTION)
    lines = ["FIX: Building collision mesh memory leak and missing terrain allocations",
             "NEW: Current and peak terrain memory tracking including caches, uploads and pending releases",
             "UPDATE: Show live GPU memory usage and budget on DX11 and DX12",
             "UPDATE: Use engine atomic functions for memory counters"]
    set_text(description, "Existing notes")
    wait(lambda: label(ID.DESCRIPTION) == "Existing notes" and enable(ID.MESSAGE), "draft ready")
    set_clipboard("\r\n".join(lines))
    wait(lambda: u.OpenClipboard(None), "acquire clipboard")
    try:
        send(subject, 0x302, 0, 0)  # WM_PASTE
        time.sleep(0.06)
    finally:
        u.CloseClipboard()
    wait(lambda: label(ID.MESSAGE) == lines[0] and label(ID.DESCRIPTION) == "Existing notes\r\n" + "\r\n".join(lines[1:]),
         "split paste keeps existing notes")
    set_text(subject, "")
    set_text(description, "")
    command(ID.SINGLE_MESSAGE_BOX)
    wait(lambda: not visible(ID.MESSAGE), "single message box")
    set_clipboard("\n".join(lines))
    send(description, 0x102, 22, 0)  # Ctrl+V
    wait(lambda: label(ID.DESCRIPTION) == "\r\n".join(lines), "LF paste displays separate lines")
    send(description, 0xB1, 0, 3)  # EM_SETSEL
    set_clipboard("NEW")
    send(description, 0x302, 0, 0)
    wait(lambda: label(ID.DESCRIPTION).startswith("NEW:"), "paste replaces selection")
    wait(lambda: enable(ID.COMMIT), "commit enabled")
    command(ID.COMMIT)
    expected = "NEW" + lines[0][3:] + "\n\n" + "\n".join(lines[1:])
    wait(lambda: g("log", "-1", "--format=%B") == expected, "saved subject and body")


test(body)
