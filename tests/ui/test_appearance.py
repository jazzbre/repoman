from harness import *

repository = fixture / "Theme project"
FONT_FACE, FONT_SIZE = 0x470, 0x472
INSPECT_TEXT = r'''
param([int64]$Handle,[string]$Needle)
Add-Type -AssemblyName UIAutomationClient
$node=[System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Handle)
$pattern=$node.GetCurrentPattern([System.Windows.Automation.TextPattern]::Pattern)
$range=$pattern.DocumentRange.FindText($Needle,$false,$false)
if ($null -eq $range) {throw "Could not find text"}
$font=$range.GetAttributeValue([System.Windows.Automation.TextPattern]::FontNameAttribute)
$size=$range.GetAttributeValue([System.Windows.Automation.TextPattern]::FontSizeAttribute)
$rgb=$range.GetAttributeValue([System.Windows.Automation.TextPattern]::ForegroundColorAttribute)
@{font=$font;size=$size;rgb=$rgb} | ConvertTo-Json -Compress
'''
u.GetSubMenu.argtypes = [w.HMENU, c.c_int]
u.GetSubMenu.restype = w.HMENU


def appearance():
    return saved_library().get("appearance", {})


def background(id):
    return int(send(control(id), 0x1000, 0, 0)).to_bytes(4, "little")[:3].hex()


def bgr(hex_color):
    return int.from_bytes(bytes.fromhex(hex_color), "little")


def choose_scheme(id, expected):
    command(id)
    wait(lambda: background(ID.CHANGES) == expected, "scheme " + expected)
    ink = {ID.LIGHT_SCHEME: "202936", ID.DARK_SCHEME: "eee7df", ID.REPO_SCHEME: "e0efff"}[id]
    for file_list in (ID.CHANGES, ID.STAGED):
        assert send(control(file_list), 0x1025, 0, 0) == bgr(expected), "file row background"
        assert send(control(file_list), 0x1023, 0, 0) == bgr(ink), "file name color"
    submenu = u.GetSubMenu(u.GetMenu(main), 3)
    assert [scheme for scheme in (ID.DARK_SCHEME, ID.LIGHT_SCHEME, ID.REPO_SCHEME) if u.GetMenuState(submenu, scheme, 0) & 8] == [id], "checked scheme"
    assert send(main, 0x120, ord("l") | (16 << 16), submenu) == (2 << 16) | 1, "menu caption and keyboard mnemonic survived the switch"


def pick_font(id, face, size, cancel=False):
    command(id)
    picker = dialog("Interface font and size" if id == ID.INTERFACE_FONT else "Diff font and size")
    assert enable(ID.WORKSPACE) and enable(ID.REFRESH)
    if cancel:
        choose(ID.WORKSPACE, 1)
        wait(lambda: label(ID.TITLE) == "Empty", "switch workspace with the font picker open")
        choose(ID.WORKSPACE, 0)
        ready(repository.name)
    else:
        for combo_id, value in [(FONT_FACE, face), (FONT_SIZE, str(size))]:
            combo = child(picker, combo_id)
            buffer = c.create_unicode_buffer(value)
            index = send(combo, 0x158, -1, c.addressof(buffer))
            assert index >= 0, (value, index)
            send(combo, 0x14E, index, 0)
            send(picker, 0x111, combo_id | (1 << 16), combo)
    answer(picker, IDCANCEL if cancel else IDOK)
    wait(lambda: menu_enabled(ID.INTERFACE_FONT), "picker completed")


def text_style(id, needle):
    script = fixture / "inspect.ps1"
    script.write_text(INSPECT_TEXT, encoding="utf8")
    return json.loads(run_on_test_desktop("powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(script), str(control(id)), needle))


def body():
    git_repository(repository, {"test.txt": "before\n"}, "Color sample")
    write(repository / "test.txt", "after\n")
    library.write_text(json.dumps({"workspaces": [{"name": "Development", "repositories": [{"kind": "Git", "root": str(repository)}]}, {"name": "Empty"}]}), encoding="utf8")
    start_at(repository)
    wait(lambda: count(ID.SPLIT_NEW) > 1, "split diff")
    assert background(ID.CHANGES) == "0e1420"
    command(ID.DIFF_MODE)
    wait(lambda: "+after" in label(ID.DIFF), "unified diff")
    for scheme, expected in [(ID.LIGHT_SCHEME, "fcfbf9"), (ID.REPO_SCHEME, "0e213b"), (ID.DARK_SCHEME, "0e1420"), (ID.LIGHT_SCHEME, "fcfbf9")]:
        send(control(ID.DIFF), 0xB1, 4, 9)
        choose_scheme(scheme, expected)
        assert "+after" in label(ID.DIFF)
        assert send(control(ID.DIFF), 0xB0, 0, 0) == (9 << 16) | 4, "unified diff selection lost"
    style = text_style(ID.DIFF, "+after")
    assert style["font"] == "Consolas" and style["rgb"] == bgr("245e36"), style

    before = bounds(ID.REPOSITORIES)
    pick_font(ID.INTERFACE_FONT, "Arial", 12)
    wait(lambda: appearance().get("interface_font") == {"family": "Arial", "points": 12}, "interface font saved")
    assert bounds(ID.REPOSITORIES)[3] - bounds(ID.REPOSITORIES)[1] > before[3] - before[1]
    pick_font(ID.DIFF_FONT, "Courier New", 14)
    wait(lambda: appearance().get("diff_font") == {"family": "Courier New", "points": 14}, "diff font saved")
    style = text_style(ID.DIFF, "+after")
    assert style["font"] == "Courier New" and abs(style["size"] - 14) < .5, style
    pick_font(ID.DIFF_FONT, "", 0, cancel=True)
    assert appearance()["diff_font"]["points"] == 14
    command(ID.HISTORY_PAGE_BUTTON)
    wait(lambda: "Color sample" in label(ID.REVISION_SUMMARY), "history summary")
    style = text_style(ID.REVISION_SUMMARY, "Color sample")
    assert style["font"] == "Arial" and style["size"] >= 12, style
    choose_scheme(ID.REPO_SCHEME, "0e213b")
    assert text_style(ID.REVISION_SUMMARY, "Color sample")["rgb"] == bgr("e0efff")
    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Empty", "switch workspace")
    assert background(ID.CHANGES) == "0e213b"
    choose(ID.WORKSPACE, 0)
    ready(repository.name)
    close()

    start_at(repository)
    assert background(ID.CHANGES) == "0e213b" and appearance()["scheme"] == "Repo"
    assert appearance()["interface_font"]["family"] == "Arial" and appearance()["diff_font"]["points"] == 14
    command(ID.DIFF_MODE)
    wait(lambda: "+after" in label(ID.DIFF), "restored diff")
    style = text_style(ID.DIFF, "+after")
    assert style["font"] == "Courier New" and abs(style["size"] - 14) < .5, style


test(body)
