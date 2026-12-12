from harness import *

alpha = fixture / "Alpha"
beta = fixture / "Beta"
gamma = fixture / "Gamma"


def child_area(image, hwnd, inner=None):
    window_area = image[0]
    area = w.RECT()
    u.GetWindowRect(hwnd, c.byref(area))
    left, top = area.left - window_area.left, area.top - window_area.top
    if inner is None:
        return left, top, left + area.right - area.left, top + area.bottom - area.top
    return left + inner.left, top + inner.top, left + inner.right, top + inner.bottom


def tab_area(image, index):
    strip = control(ID.REPOSITORIES)
    item = w.RECT()
    assert send(strip, 0x198, index, c.addressof(item)) != -1
    return child_area(image, strip, item)


def pixels_in(image, area):
    left, top, right, bottom = area
    return [pixel(image, x, y) for y in range(top, bottom) for x in range(left, right)]


def frames(area_of, count=6, pause=0.12):
    captured = []
    for _ in range(count):
        image = capture(main.handle)
        captured.append(pixels_in(image, area_of(image)))
        time.sleep(pause)
    return captured


def animates(area_of):
    return len({bytes(b"".join(bytes(color) for color in frame)) for frame in frames(area_of)}) > 1


def first_tab(image):
    return tab_area(image, 0)


def second_tab(image):
    return tab_area(image, 1)


def workspace_box(image):
    return child_area(image, control(ID.WORKSPACE))


def body():
    executable = gated_build()
    for repository in (alpha, beta, gamma):
        git_repository(repository, {"a.txt": "1\n"}, "Initial")
    library.write_text(json.dumps({"workspaces": [
        {"name": "Development", "repositories": [{"root": str(repository), "kind": "Git"} for repository in (alpha, beta)]},
        {"name": "Other", "repositories": [{"root": str(gamma), "kind": "Git"}]},
    ]}), encoding="utf-8")
    session.write_text(json.dumps({"active_workspace": "Development", "active_repositories": {"Development": str(alpha)}}), encoding="utf-8")
    start_at(alpha, executable)
    settled()
    time.sleep(0.5)
    assert not animates(first_tab) and not animates(workspace_box), "idle tabs stay still"

    hold("write-Alpha")
    command(ID.FETCH)
    entered("write-Alpha")
    time.sleep(0.6)
    assert animates(first_tab), "the busy tab shows a spinner"
    assert not animates(second_tab), "the idle tab stays still"
    assert animates(workspace_box), "the workspace with busy work shows a spinner"
    shot(main, "activity-spinner.png", [ID.WORKSPACE, ID.REPOSITORIES])

    choose(ID.WORKSPACE, 1)
    wait(lambda: label(ID.TITLE) == "Gamma", "other workspace opened")
    assert u.IsWindowVisible(control(ID.CHANGES)), "painting resumes after a workspace switch"
    time.sleep(0.3)
    assert not animates(first_tab) and not animates(workspace_box), "the idle workspace stays still"
    choose(ID.WORKSPACE, 0)
    wait(lambda: label(ID.TITLE) == "Alpha", "back in the busy workspace")
    assert animates(first_tab), "spinner still runs after switching back"

    release("write-Alpha")
    settled()
    time.sleep(0.3)
    assert not animates(first_tab) and not animates(workspace_box), "the spinner stops when the work ends"


test(body)
