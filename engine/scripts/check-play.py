#!/usr/bin/env python3
"""Finishes the three small games as a player: python scripts/check-play.py [-v] [GAME..]

From engine/, after `cargo build --release -p aero -p aero-run`. The player role only sees, hears and presses what a
person could. Time waits between the moves, so every run is the same. The games run at once, on copies.
"""
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
import os
import shutil
from pathlib import Path

ENGINE = Path(__file__).resolve().parent.parent
TOOL = ENGINE / "target/release" / ("aero.exe" if os.name == "nt" else "aero")

# Moves, and the words that the player must see or hear at their end.
GAMES = {
    "platformer": [
        ("right 1.2s, jump+right 0.5s, wait 0.7s", "1 coins"),
        ("jump+right 0.5s, wait 0.9s, right 0.15s", "2 coins"),
        ("right 0.7s, wait 0.6s", "crate"),
        ("jump+right 0.6s, wait 1.1s", "3 coins"),
        ("right 1.5s", "3 coins YOU WIN"),
    ],
    "chase": [
        ("right+sprint 2.85s", "1 of 3 crystals"),
        ("right+sprint 0.4s, forward+sprint 3.1s, left+sprint 0.5s", "2 of 3 crystals"),
        ("forward+sprint 0.2s, left+sprint 2.9s, back+sprint 0.3s", "The gate in the east is open"),
        ("forward+sprint 0.4s, right+sprint 3.4s, back+sprint 3.6s, right+sprint 0.8s", "You got away"),
    ],
    "embers": [
        ("right 1.2s, jump+right 0.6s, right 0.55s", "1 of 3 embers"),
        ("wait 3.8s, right 0.45s, wait 2.6s", "2 of 3 embers"),
        ("right 1.8s", "The gate is open. Use the powder"),
        ("use, left 1s, wait 2.5s", "The gate is open"),
        ("jump+right 1s, right 3s", "You made it"),
    ],
}


def run(*commands, role=()):
    done = subprocess.run([str(TOOL), "do", *map(str, commands[:1]), *role, "--", *commands[1:]],
                          cwd=ENGINE, capture_output=True, text=True, timeout=90)
    said = (done.stdout + done.stderr).strip()
    if done.returncode:
        raise AssertionError(f"{commands[1:]}: {said}")
    return said


def finish(name):
    folder = Path(tempfile.mkdtemp(prefix=f"aero-{name}-"))
    shutil.copy(ENGINE / "games" / name / "start.aero", folder)
    shutil.copytree(ENGINE / "games" / name / "code", folder / "code")
    told, failed, started = [str(folder)], None, time.time()
    try:
        told.append(run(folder, "open; pace step; restart"))
        for moves, wanted in GAMES[name]:
            said = run(folder, f"play {moves}", role=["player"])
            told.append(f"> {moves}\n    {said}")
            if wanted.lower() not in said.lower():
                raise AssertionError(f"no '{wanted}' after: {moves}")
        told.append(run(folder, "shot 960; perf"))
    except Exception as why:
        failed = f"{type(why).__name__}: {why}"
        subprocess.run([str(TOOL), "do", str(folder), "--", "shot 960; ls player"], capture_output=True, timeout=30)
    subprocess.run([str(TOOL), "do", str(folder), "--", "close"], capture_output=True, timeout=30)
    if not failed:
        shutil.rmtree(folder, ignore_errors=True)
    return name, failed, told, time.time() - started


def main():
    names = [a for a in sys.argv[1:] if a != "-v"] or list(GAMES)
    failures = 0
    with ThreadPoolExecutor(3) as pool:
        for name, failed, told, seconds in pool.map(finish, names):
            print(f"{'FAILED' if failed else 'ok    '}  {name}, {len(GAMES[name])} moves, {seconds:.1f} s")
            if failed or "-v" in sys.argv:
                print("\n".join(told) + (f"\n{failed}" if failed else ""))
            failures += bool(failed)
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
