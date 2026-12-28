#!/usr/bin/env python3
"""Sends random and damaged commands to a hidden copy of a game, to see whether anything brings it down.

fuzz_live.py GAME [fast|integrated|software] [SEED] [ROUNDS]     The last commands are in /tmp/aero-fuzz/GAME-SEED/sent.log
"""
import os, random, re, shutil, socket, struct, subprocess, sys, tempfile, time

game, gpu = sys.argv[1].rstrip("/"), (sys.argv[2:] + ["fast"])[0]
seed, rounds = int((sys.argv[3:] + ["1"])[0]), int((sys.argv[4:] + ["2000"])[0])
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
run = os.environ.get("RUN") or os.path.join(os.environ.get("CARGO_TARGET_DIR", root + "/target"), "release/aero-run" + (".exe" if os.name == "nt" else ""))
place = f"{tempfile.gettempdir()}/aero-fuzz/{os.path.basename(game)}-{seed}"
shutil.rmtree(place, ignore_errors=True)
shutil.copytree(game, place, ignore=shutil.ignore_patterns(".aero"))
os.makedirs(place + "/.aero")
if os.path.isdir(place + "/code"):
    subprocess.run([os.path.join(os.path.dirname(run), "aero" + (".exe" if os.name == "nt" else "")), "do", place, "--", "code"], check=True)
log = open(place + "/run.log", "w")
child = subprocess.Popen([run, place, "--hidden", "--no-guard", *os.environ.get("AERO_VALIDATE", "" if os.name == "nt" else "--validate").split(), "--gpu", gpu, "--size", "320x180"], stdout=log, stderr=log)
path = place + "/.aero/live"
while not os.path.exists(path):
    if child.poll() is not None: sys.exit(open(place + "/run.log").read())
    time.sleep(0.05)
if os.name == "nt":
    # Windows has a port of this computer there, and a secret that comes first.
    address, secret = open(path).read().split()
    line = socket.create_connection((address.split(":")[0], int(address.split(":")[1])))
    line.sendall(secret.encode())
else:
    line = socket.socket(socket.AF_UNIX); line.connect(path)
line.settimeout(float(os.environ.get("WAIT", "30")))

def ask(commands, role="builder"):
    body = f"fuzz {role}\n{commands}".encode("utf-8", "surrogateescape")
    line.sendall(struct.pack("<I", len(body)) + body)
    def take(n):
        out = b""
        while len(out) < n:
            part = line.recv(n - len(out))
            if not part: raise ConnectionError
            out += part
        return out
    return take(struct.unpack("<I", take(4))[0]).decode("utf-8", "replace")

def whole(command):
    out = ask(command)
    for _ in range(20):
        rest = ask("more")
        if "nothing" in rest or "no more" in rest or not rest.strip() or rest in out: break
        out += "\n" + rest
    return out

r = random.Random(seed)
text = whole("help")
components = re.search(r"components: (.*)", text, re.S).group(1).split()
fields = {c: re.findall(r"^  (\w+): (\w+)", whole("help " + c), re.M) for c in components}
verbs = [v for v in re.findall(r"^(\w+)", text, re.M) if v not in ("components", "quit", "code", "ship")]
odd = ["0", "-0", "1", "-1", "0.5", "1e-30", "1e30", "-1e30", "3.4e38", "nan", "inf", "-inf", "255", "256", "65536", "2147483648", "4294967295",
       "-2147483649", "99999999999999999999", "true", "none", "''", '"', "{", "}", "é", "..", "*", "a" * 300, "1,2,3", "0,0,0", "1e20,-1e20,1e20", "nan,0,0"]
names = lambda: re.findall(r"^(\w+)", ask("ls"), re.M)[:200] or ["x"]
known = names()

def value(kind):
    if r.random() < 0.4: return r.choice(odd)
    n = {"vec2": 2, "vec3": 3, "vec4": 4, "color": 4}.get(kind, 1)
    size = r.choice([1, 1, 1, 10, 1000, 1e6])
    if kind in ("entity", "link", "name"): return r.choice(known)
    return ",".join(f"{r.uniform(-1, 1) * size:.3f}" if r.random() < 0.7 else str(r.randint(0, 9)) for _ in range(n))

def parts(c, most=4):
    some = r.sample(fields[c], min(len(fields[c]), r.randint(0, most)))
    return " ".join([c] + [f"{f}={value(k)}" for f, k in some])

def command():
    pick, c, name = r.random(), r.choice(components), r.choice(known)
    if pick < 0.30: return f"add {r.choice([name, 'f%d' % r.randint(0, 40)])} place position={r.uniform(-9, 9):.2f},{r.uniform(0, 9):.2f},{r.uniform(-9, 9):.2f} " + " ".join(parts(r.choice(components)) for _ in range(r.randint(1, 3)))
    if pick < 0.55 and fields[c]:
        f, k = r.choice(fields[c]); return f"set {r.choice([name, '*'])}.{c}.{f}{r.choice(['=', '=', '+=', '-=', '*='])}{value(k)}"
    if pick < 0.62: return f"del {name}" + r.choice(["", "." + c])
    if pick < 0.66: return f"copy {name} {r.choice(['3', '0', '-1', 'new', '40'])} {r.choice(['by 1,0,0', 'by nan,0,0', 'place.position=1,2,3', ''])}"
    if pick < 0.70: return r.choice(["undo", "restart", "more", "changes", f"try 1s set {name}.{c}.x=1", f"rename {name} {r.choice(odd)}"])
    if pick < 0.85:   # any command with any words
        words = [r.choice(verbs)] + [r.choice(odd + known + components + verbs) for _ in range(r.randint(0, 4))]
        return " ".join(w[:40] for w in words)
    if pick < 0.95: return f"step {r.randint(1, 20)}t"
    s = list(command()); [s.__setitem__(r.randrange(len(s)), r.choice("{};=.,*\"' \x00\x7f\n9")) for _ in range(3) if s]   # damaged
    return "".join(s)

sent = open(place + "/sent.log", "w", errors="surrogateescape")
slow, count, refused = [], 0, 0
try:
    for i in range(rounds):
        some = command() if r.random() < 0.93 else "shot 64"     # one by one: a list ends at the first that is refused
        if re.search(r"\b(quit|keep|code|ship)\b", some): continue
        sent.write(some + "\n"); sent.flush()
        t = time.time(); reply = ask(some, r.choice(["builder"] * 9 + ["player"])); t = time.time() - t
        count += 1; refused += "ERR" in reply
        if t > 2.0: slow.append((round(t, 1), some[:300]))
        if i % 20 == 0: known = names()
    ask("step 60t"); print("still alive after", rounds, "rounds with seed", seed, "-", refused, "of", count, "had something refused")
except (ConnectionError, TimeoutError, OSError) as e:
    print("BROKEN:", type(e).__name__, "exit", child.poll()); print(open(place + "/sent.log").read().splitlines()[-1][:1500])
finally:
    child.terminate(); child.wait(); log.close()
for s in slow[:5]: print("slow:", *s)
bad = [l for l in open(place + "/run.log", errors="replace") if re.search(r"panic|VUID|ERROR|overflow", l)]
print("".join(bad[:12]))
