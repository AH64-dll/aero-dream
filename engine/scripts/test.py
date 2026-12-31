#!/usr/bin/env python3
"""Builds all test programs once and runs them side by side: python scripts/test.py [-p CRATE ..]

`cargo test` runs one program after another, which takes several times as long. Doc tests aren't included:
run `cargo test --release --workspace --doc` for those.
"""
import json
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ENGINE = Path(__file__).resolve().parent.parent
AT_ONCE = max(1, (os.cpu_count() or 4) // 3)
LIMIT = 280


def build(which):
    command = ["cargo", "test", "--release", "--lib", "--bins", "--tests", "--no-run", "--message-format=json"]
    done = subprocess.run(command + which, cwd=ENGINE, capture_output=True, text=True, encoding="utf8")
    programs = []
    for line in done.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-message" and message["message"]["level"] == "error":
            print(message["message"]["rendered"])
        if message.get("executable") and message["profile"]["test"]:
            folder = os.path.dirname(message["manifest_path"])
            programs.append((message["target"]["name"], message["executable"], folder))
    if done.returncode:
        sys.exit(done.stderr[-2000:])
    return programs


def run(program):
    name, exe, folder = program
    started = time.time()
    try:
        done = subprocess.run([exe, "--test-threads=3"], cwd=folder, capture_output=True, timeout=LIMIT)
        code, said = done.returncode, (done.stdout + done.stderr).decode("utf8", "replace")
    except subprocess.TimeoutExpired as late:
        code, said = f"no end after {LIMIT} s", (late.stdout or b"").decode("utf8", "replace")
    return name, code, said, time.time() - started


def main():
    programs = build(sys.argv[1:] or ["--workspace"])
    passed, failed = 0, 0
    with ThreadPoolExecutor(AT_ONCE) as pool:
        for name, code, said, seconds in pool.map(run, programs):
            count = sum(int(n) for n in re.findall(r"(\d+) passed", said))
            passed += count
            if code == 0:
                print(f"ok      {name:18} {count:4} passed {seconds:6.1f} s")
                continue
            failed += 1
            print(f"FAILED  {name:18} {count:4} passed, exit {code}")
            at = said.find("failures:")
            if at < 0:
                # It ended in the middle. One after the other shows in which test.
                exe = next(p for p in programs if p[0] == name)
                again = subprocess.run([exe[1], "--test-threads=1", "--nocapture"], cwd=exe[2], capture_output=True, timeout=LIMIT)
                said = f"alone, exit {again.returncode}: " + (again.stdout + again.stderr).decode("utf8", "replace")
            print("    " + "\n    ".join((said[at:] if at >= 0 else said[-2000:]).splitlines()[:60]))
    print(f"{passed} tests passed in {len(programs)} programs, {failed} programs failed")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
