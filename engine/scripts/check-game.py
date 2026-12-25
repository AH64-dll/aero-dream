#!/usr/bin/env python3
"""Plays a real game while its code changes, breaks and crashes: python scripts/check-game.py [fast|integrated]

From engine/, after `cargo build --release -p aero -p aero-run`. Each story has its own copy of games/chase, and they
all run at once.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ENGINE = Path(__file__).resolve().parent.parent
TOOL = ENGINE / "target/release" / ("aero.exe" if os.name == "nt" else "aero")
# Runs in each tick, also after the player was caught.
WALK = "        if visitor.end != 0 {\n            walker.wish"
FIELD = "        turned: Vec2 = Vec2::ZERO;\n"
CRASHES = {
    "panic": 'panic!("too old")',
    "wild pointer": "unsafe { std::ptr::write_volatile(8 as *mut u32, 1) }",
    "endless loop": "loop { std::hint::spin_loop() }",
}


class Game:
    def __init__(self, gpu):
        self.folder = Path(tempfile.mkdtemp(prefix="aero-game-"))
        for part in ["start.aero", "code"]:
            of = ENGINE / "games/chase" / part
            (shutil.copytree if of.is_dir() else shutil.copy)(of, self.folder / part)
        self.source = (self.folder / "code/lib.rs").read_text("utf8")
        self.crashes = 0
        self.told = [str(self.folder)]
        self.env = dict(os.environ, AERO_GPU=gpu)

    def do(self, commands, role=(), fails=False):
        command = [str(TOOL), "do", str(self.folder), *role, "--", commands]
        done = subprocess.run(command, cwd=ENGINE, env=self.env, capture_output=True, text=True, timeout=60)
        said = (done.stdout + done.stderr).strip()
        self.told.append(f"> {commands}\n    " + said.replace("\n", "\n    "))
        assert (done.returncode != 0) == fails, f"{commands}: exit {done.returncode}"
        return said

    def send(self, commands):
        """For what may crash the game: with or without an answer."""
        return subprocess.run([str(TOOL), "do", str(self.folder), "--", commands], capture_output=True, text=True, timeout=60)

    def crash(self, times):
        """Waits until it has crashed so often and answers again. Gives what the last crash said."""
        said, started = [], time.time()
        while time.time() - started < 40:
            output = (self.folder / ".aero/output").read_text("utf8", "replace")
            said = [line for line in output.splitlines() if line.startswith("the game crashed")][self.crashes:]
            if len(said) >= times and self.send("get player.place.position").returncode == 0:
                self.crashes += len(said)
                self.told.append(f"    after {time.time() - started:.1f} s: {said[-1]}")
                return said[-1]
            time.sleep(0.1)
        raise AssertionError(f"no {times} crashes, but {said}")

    def write(self, source):
        (self.folder / "code/lib.rs").write_text(source, "utf8", newline="\n")

    def number(self, what):
        return float(re.search(r"-?\d+(\.\d+)?", self.do(f"get {what}"))[0])

    def place(self):
        return [float(n) for n in re.findall(r"-?\d+(?:\.\d+)?", self.do("get player.place.position"))[:3]]


    def stays(self, before, why):
        after = self.place()
        assert abs(after[0] - before[0]) < 0.5, f"{why}: the player was at {before} and is at {after}"


def swaps(game):
    """New code in the running game, and code that must never reach it."""
    start = game.place()
    game.do("play right 1s", ["player"])
    walked = game.place()
    assert abs(walked[0] - start[0]) > 2, f"walked from {start} to {walked}"
    aged = game.source.replace(FIELD, FIELD + "        height: f32 = 7.0;\n")
    game.write(aged)
    assert "new fields in visitor" in game.do("code")
    assert game.number("player.visitor.height") == 7
    game.stays(walked, "new code")
    game.write(game.source.replace("fn look(", "fn look(("))
    assert "code/lib.rs" in game.do("code", fails=True)
    game.write(aged.replace(WALK, '        panic!("on the first tick");\n' + WALK))
    assert "on the first tick" in game.do("code", fails=True)
    assert game.number("player.visitor.height") == 7
    game.write(game.source)
    game.do("code")
    game.do("play left 1s; shot 640", ["player"])
    assert (game.folder / ".aero/shot-1.png").stat().st_size > 10000


def crashes(how):
    """What crashes after its trial costs a moment, but not the world. The code from before runs again."""
    def story(game):
        game.do("play right 1s", ["player"])
        before = game.place()
        aged = game.source.replace(FIELD, FIELD + "        age: u32 = 0;\n")
        # The trial has 120 ticks.
        late = f"        visitor.age += 1;\n        if visitor.age > 150 {{ {CRASHES[how]}; }}\n"
        game.write(aged.replace(WALK, late + WALK))
        game.do("code")
        why = game.crash(1)
        assert "with the code from before the last swap" in why and "stands still" not in why, why
        assert ("one tick" if how == "endless loop" else "signal") in why, why
        game.stays(before, how)
        game.do("shot 640")
    return story


def stands_still(game):
    """A world that crashes the only code there is waits until somebody repairs it."""
    doomed = game.source.replace(FIELD, FIELD + "        doom: u32 = 0;\n")
    game.write(doomed.replace(WALK, '        if visitor.doom == 1 { panic!("doom"); }\n' + WALK))
    game.do("code")
    game.do("code")
    before = game.place()
    game.send("set player.visitor.doom=1")
    why = game.crash(3)
    assert "time stands still" in why, why
    assert game.number("player.visitor.doom") == 1
    assert "doom" in game.do("code", fails=True), "the trial begins in the same world"
    game.do("set player.visitor.doom=0; pace real; step 1t")
    game.stays(before, "repaired")


def play(name, story, gpu):
    game, failed = Game(gpu), None
    try:
        game.do("open")
        story(game)
    except Exception as why:
        failed = f"{type(why).__name__}: {why}"
    output = game.folder / ".aero/output"
    said = output.read_text("utf8", "replace")[-3000:] if output.exists() else ""
    game.send("close")
    if not failed:
        shutil.rmtree(game.folder, ignore_errors=True)
    return name, failed, game.told, said


def main():
    gpu = sys.argv[1] if len(sys.argv) > 1 else "fast"
    stories = {"swaps": swaps, "stands still": stands_still, **{how: crashes(how) for how in CRASHES}}
    failures = 0
    with ThreadPoolExecutor(len(stories)) as pool:
        for name, failed, told, said in pool.map(lambda s: play(*s, gpu), stories.items()):
            print(f"{'FAILED' if failed else 'ok    '}  {name}")
            if failed or "-v" in sys.argv:
                print("\n".join(told) + f"\n{said}\n{failed or ''}")
            failures += bool(failed)
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
