#!/usr/bin/env python3
"""How well an agent works with the engine: twenty tasks, checked by themselves, with everything it sent and got counted.

agent-test.py new FOLDER     copies the yard, writes FOLDER/TASKS.md and starts the game
agent-test.py check FOLDER   says which tasks are done, and what they cost
"""
import json, math, os, re, shutil, subprocess, sys
HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
AERO = os.path.join(HERE, "target/release/aero")

TASKS = [
    "How many metres are between crate-3 and the player? Write the number.",
    "Make all crates red.",
    "Hang a light called lamp-2 three metres above the table.",
    "Build a fence: ten posts called post.. as thin boxes 1.2 m high, 1.5 m apart, from x=5 on along +x, at z=-12. They are solid.",
    "What is the largest thing that the camera `overview` sees, besides the floor? Write its name.",
    "Make it seven in the evening, with fog that hides half of the light at 200 m.",
    "One crate hangs in the air, because nothing makes it fall. Find it and make it a falling body like the others. Write its name.",
    "Bring the model files/signal-lamp.glb (beside this list) into the game and put it at 3,0,3 as `beacon`.",
    "Turn the wall into bricks that can break, and blow it up, so that pieces lie around.",
    "The windmill should turn around its Z axis at 0.8 radians per second. Use a component `spin` with a field `speed`, in the game's code.",
    "Coins aren't collected properly: the player walks through them and the count goes wild. Find the fault and fix it. Each coin counts once and disappears.",
    "Play as the player (not as builder): walk to a coin and collect it. Write what you were told about it, in a few words.",
    "The player should jump about 1.3 m high with the jump action.",
    "Move the table two metres to the left (-x), then take that back.",
    "Add three guards called guard.. as red capsules at any places on the floor, that walk (component walker).",
    "Which part of the engine takes the most time in a tick right now? Write its name.",
    "Make a pool of water called pool around -15,1,8, about 8 m wide and 2 m deep, with a wooden box floating in it.",
    "Show the number of coins on the screen, at the top left, as `Coins: N`. It has to follow the real number.",
    "The door should slide up by 2 m when the player steps on the mat, and come down again when they leave.",
    "Keep everything, restart the game, and make sure that it is all still there.",
]

INTRO = """# Twenty small tasks in a running game

You have never seen this engine. Its guide is `{guide}`: read that first. The game runs already, in `{folder}`.
Use this for every command, so that what it costs can be counted:

    {aero} do {folder} -- "COMMANDS"          (as the player: {aero} do {folder} player -- "play forward 1s")

Do the tasks in order. Don't read the engine's source: what you need to know is in the guide and behind `help`.
Where a task says "write", put a line `NUMBER: ANSWER` into `{folder}/ANSWERS.txt`.
At the end add a line `NOTES: ` there with what was confusing or took more than one try, in a few sentences.
"""


def ask(folder, words):
    out = subprocess.run([AERO, "live", folder, "checker", "builder", "--", words], capture_output=True, text=True, timeout=60)
    return (out.stdout + out.stderr).strip()


def numbers(text, field):
    found = re.search(field + r"=([-0-9.,e]+)", text)
    return [float(n) for n in found.group(1).split(",")] if found else []


def check(folder):
    get = lambda words: ask(folder, "get " + words)
    answers = {}
    path = os.path.join(folder, "ANSWERS.txt")
    text = open(path).read() if os.path.exists(path) else ""
    for number, answer in re.findall(r"^(\d+): *(.*)$", text, re.M):
        answers[int(number)] = answer
    said = lambda n: answers.get(n, "").lower()
    code = open(os.path.join(folder, "code/lib.rs")).read()
    start = open(os.path.join(folder, "start.aero")).read()
    near = lambda a, b, by=0.3: len(a) == len(b) and all(abs(x - y) <= by for x, y in zip(a, b))

    def reds(name):
        tint, color = numbers(get(name), "tint"), numbers(get(name), "color")
        return any(len(c) >= 3 and c[0] > 0.4 and c[1] < 0.35 and c[2] < 0.35 for c in (tint, color))

    def moves(words, name, field, before=None):
        old = get(name)
        ask(folder, words)
        return old, get(name)

    def count(name, component):
        names = [name] + [f"{name}-{i}" for i in range(1, 16)]
        return sum(component in get(n) and "ERROR" not in get(n) for n in names)

    def distance():
        n = re.search(r"\d+(\.\d+)?", said(1))
        return n is not None and abs(float(n.group()) - math.dist((-2, 0.5, -5), (0, 0.9, 6))) < 0.6

    def turns():
        old, new = moves("pace step; step 20t", "windmill", "rotation")
        return "spin" in old and old != new

    def door():
        at = numbers(get("player"), "position")
        closed = numbers(get("door"), "position")
        ask(folder, "pace step; set player.place.position=-6,0.9,-2; step 3s")
        up = numbers(get("door"), "position")
        ask(folder, "set player.place.position=0,0.9,8; step 4s")
        down = numbers(get("door"), "position")
        ask(folder, "set player.place.position=" + ",".join(map(str, at or [0, 0.9, 6])))
        return len(up) == 3 and up[1] - closed[1] > 1.4 and abs(down[1] - closed[1]) < 0.3

    def jumps():
        ask(folder, "pace step; set player.place.position=0,1.0,9; step 1s")
        low = numbers(get("player"), "position")
        subprocess.run([AERO, "live", folder, "checker", "player", "--", "play jump 0.2s"], capture_output=True, timeout=60)
        top = low[1]
        for _ in range(30):
            ask(folder, "step 2t")
            top = max(top, numbers(get("player"), "position")[1])
        return 0.9 < top - low[1] < 1.8

    def coins():
        label = ask(folder, "ls label")
        ask(folder, "set player.visitor.coins=7; pace step; step 3t")
        return "Coins: 7" in ask(folder, "get *.label") or "Coins: 7" in ask(folder, "ls *.label")

    def one_coin():
        ask(folder, "set player.visitor.coins=0; add coin-check place position=20,1,20 coin; set player.place.position=20,1,20; pace step; step 10t")
        got = numbers(get("player"), "coins")
        gone = "no entity" in get("coin-check") or "did you mean" in get("coin-check")
        ask(folder, "set player.place.position=0,1,6")
        return got == [1.0] and gone

    checks = {
        1: distance,
        2: lambda: all(reds(c) for c in ("crate", "crate-2", "crate-3", "crate-4")),
        3: lambda: "light" in get("lamp-2") and near(numbers(get("lamp-2"), "position"), [4, 3.6, -3], 0.7),
        4: lambda: count("post", "body") == 10,
        5: lambda: any(w in said(5) for w in ("tower", "wall")),
        6: lambda: numbers(get("sky"), "hour") == [19.0] and numbers(get("sky"), "fog") == [200.0],
        7: lambda: "crate-4" in said(7) and "body" in get("crate-4"),
        8: lambda: "signal-lamp" in get("beacon") and near(numbers(get("beacon"), "position"), [3, 0, 3], 0.6),
        9: lambda: "breakable" in start and "brick" in start and "blast" in (start + code + ask(folder, "ls blast")),
        10: turns,
        11: one_coin,
        12: lambda: len(said(12)) > 3,
        13: jumps,
        14: lambda: near(numbers(get("table"), "position"), [4, 0.4, -3], 0.05),
        15: lambda: count("guard", "walker") >= 3,
        16: lambda: any(w in said(16) for w in ("physics", "sound", "minds", "terrain", "animation")),
        17: lambda: "water" in get("pool") and near(numbers(get("pool"), "position"), [-15, 1, 8], 1.5),
        18: coins,
        19: door,
        20: lambda: all(w in start for w in ("lamp-2", "beacon", "guard", "pool")),
    }
    good = 0
    for n in sorted(checks):
        try:
            done = bool(checks[n]())
        except Exception as why:
            done = False
            print(f"   (check {n}: {why})")
        good += done
        print(f"{'ok    ' if done else 'FAILED'} {n:2} {TASKS[n - 1][:90]}")
    print(f"{good} of {len(checks)} tasks")
    tally = os.path.join(folder, ".aero/tally")
    if os.path.exists(tally):
        calls = [json.loads(line) for line in open(tally)]
        sent, got = sum(c["sent"] for c in calls), sum(c["got"] for c in calls)
        ms, bad = sum(c["ms"] for c in calls), sum(c["bad"] for c in calls)
        guide = os.path.getsize(os.path.join(HERE, "../.claude/skills/aero-game/SKILL.md"))
        print(f"{len(calls)} calls, {bad} with an error, {ms / 1000:.1f} s of waiting for the engine")
        print(f"{sent} letters sent, {got} got, {guide} in the guide: about {(sent + got + guide) // 4} tokens, without its code and pictures")


def new(folder):
    shutil.copytree(os.path.join(HERE, "fixtures/agent-test/game"), folder)
    shutil.copytree(os.path.join(HERE, "fixtures/agent-test/files"), os.path.join(folder, "../files"), dirs_exist_ok=True)
    folder = os.path.abspath(folder)
    guide = os.path.abspath(os.path.join(HERE, "../.claude/skills/aero-game/SKILL.md"))
    text = INTRO.format(folder=folder, aero=AERO, guide=guide) + "\n" + "\n".join(f"{i}. {t}" for i, t in enumerate(TASKS, 1)) + "\n"
    open(os.path.join(folder, "../TASKS.md"), "w").write(text)
    os.makedirs(os.path.join(folder, ".aero"), exist_ok=True)
    print(subprocess.run([AERO, "do", folder, "--", "open"], capture_output=True, text=True).stdout.strip())
    open(os.path.join(folder, ".aero/tally"), "w").close()
    print(os.path.abspath(os.path.join(folder, "../TASKS.md")))


{"new": new, "check": check}[sys.argv[1]](sys.argv[2])
