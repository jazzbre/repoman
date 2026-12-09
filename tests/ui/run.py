import argparse
import os
import subprocess
import sys
import time
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8", errors="replace")
TESTS = Path(__file__).resolve().parent
ROOT = TESTS.parents[1]
TARGET = ROOT / ".temp/target-test"

parser = argparse.ArgumentParser(description="Build RepoMan and drive it through its windows to check every feature.")
parser.add_argument("names", nargs="*", help="tests to run, for example submodules or test_forms.py; all when empty")
parser.add_argument("--exe", help="run against this executable instead of building one")
parser.add_argument("--no-build", action="store_true", help="reuse the last test build")
parser.add_argument("--retries", type=int, default=1, help="how often a failing test is run again")
parser.add_argument("--keep", action="store_true", help="keep each fixture folder for inspection")
options = parser.parse_args()

executable = Path(options.exe).resolve() if options.exe else TARGET / "release/repoman.exe"
if not options.exe and not options.no_build:
    subprocess.run(["cargo", "build", "--release", "--target-dir", str(TARGET)], cwd=ROOT, check=True)

available = sorted(TESTS.glob("test_*.py"))
wanted = [name.removeprefix("test_").removesuffix(".py") for name in options.names]
selected = [path for path in available if not wanted or path.stem.removeprefix("test_") in wanted]
missing = set(wanted) - {path.stem.removeprefix("test_") for path in selected}
if missing:
    sys.exit(f"Unknown tests: {', '.join(sorted(missing))}")

environment = dict(os.environ, REPOMAN_EXE=str(executable), PYTHONIOENCODING="utf-8")
results = []
for path in selected:
    started = time.monotonic()
    for attempt in range(options.retries + 1):
        process = subprocess.run([sys.executable, str(path), *(["--keep"] if options.keep else [])], cwd=ROOT,
                                 env=environment, capture_output=True, text=True, encoding="utf-8", errors="replace")
        output = (process.stdout + process.stderr).strip()
        last_line = (process.stdout.strip().splitlines() or [""])[-1]
        result = "PASS" if last_line == "PASS" else "SKIP" if last_line.startswith("SKIP") else "FAIL"
        if process.returncode != 0:
            result = "FAIL"
        if result != "FAIL" or attempt == options.retries:
            break
        print(f"retry {path.stem}", flush=True)
    results.append((path.stem, result))
    print(f"{result} {path.stem} {time.monotonic() - started:.0f}s" + (f" ({last_line[5:]})" if result == "SKIP" else ""), flush=True)
    if result == "FAIL":
        print("    " + "\n    ".join(output.splitlines()[-12:]), flush=True)

failed = [name for name, result in results if result == "FAIL"]
skipped = [name for name, result in results if result == "SKIP"]
summary = f"\n{len(results) - len(failed) - len(skipped)} of {len(results)} passed"
if skipped:
    summary += f"; skipped: {', '.join(skipped)}"
if failed:
    summary += f"; failed: {', '.join(failed)}"
print(summary)
sys.exit(1 if failed else 0)
