"""Run with dbus-run-session -- python3 tests/ui/linux_diff_font.py PATH_TO_REPOMAN."""
from contextlib import contextmanager
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


@contextmanager
def running(*args, **options):
    with subprocess.Popen(args, **options) as process:
        try:
            yield process
        finally:
            process.terminate()


def stroke_coverage(environment):
    # Sample inside the old file pane, clear of the line numbers and the divider.
    frame = subprocess.check_output(["grim", "-s", "1.25", "-g", "840,140 120x104", "-t", "ppm", "-"], env=environment)
    header, size, maximum, data = frame.split(b"\n", 3)
    assert header == b"P6" and maximum == b"255"
    width = int(size.split()[0])
    stride = width * 3
    removed = bytes.fromhex("482e36")
    # Only the top bars of alternating 5s and 7s span more than half the line.
    rows = (data[start:start + stride] for start in range(0, len(data), stride))
    return max((sum(red >= 180 for red in row[::3]) for row in rows if removed in row), default=0) / width


Path(".temp").mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=".temp") as directory:
    root = Path(directory).resolve()
    repo = root / "repo"
    subprocess.run(["git", "init", "-q", repo], check=True)
    sample = repo / "lines.txt"
    sample.write_text("context\n" * 104 + "57" * 40 + "\n")
    subprocess.run(["git", "add", sample], cwd=repo, check=True)
    subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.org",
                    "commit", "-qm", "Sample"], cwd=repo, check=True)
    sample.write_text("context\n" * 104)
    config = root / "sway.conf"
    config.write_text('xwayland disable\ndefault_border none\noutput * mode 1920x1200 scale 1.25\n'
                      'exec printenv WAYLAND_DISPLAY > display\n')
    environment = dict(os.environ, WLR_BACKENDS="headless", WLR_RENDERER="pixman", HOME=str(root),
                       XDG_CONFIG_HOME=str(root / "config"), GSETTINGS_BACKEND="memory", GDK_BACKEND="wayland")
    settings = root / "config/repoman/workspaces.json"
    settings.parent.mkdir(parents=True)
    settings.write_text('{"workspaces":[{"name":"Sample"}],'
                        '"appearance":{"diff_font":{"family":"DejaVu Sans Mono","points":9}}}')
    with running("sway", "-c", config, cwd=root, env=environment) as compositor:
        display = root / "display"
        deadline = time.monotonic() + 30
        while not (display.exists() and display.read_text().strip()):
            assert compositor.poll() is None and time.monotonic() < deadline, "Headless Sway failed to start"
            time.sleep(0.1)
        environment.update(WAYLAND_DISPLAY=display.read_text().strip(), GSK_RENDERER="ngl")
        with running(sys.argv[1], repo, env=environment) as process:
            while not (coverage := stroke_coverage(environment)):
                assert process.poll() is None and time.monotonic() < deadline, "Missing removed line 105"
                time.sleep(0.25)
            assert coverage > 0.5, f"Faint top strokes at 125% ({coverage:.0%} coverage)"
            print(f"PASS: top strokes at 125% ({coverage:.0%} coverage)")
