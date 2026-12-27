#!/usr/bin/env python3
"""audit.py [[+]CRATE...]: how much of the engine Rattle can prove memory safe as it is, with no contracts written.

For each crate, below before above: its interface, its contracts, then a trial of its proofs. A trial that leaves no
goal open is followed by the full proof. What a crate needs from those below it is taken from their contracts, so a
crate can pass although one below it doesn't: that is said at the end. Results: ~/engine-work/proof-out/CRATE.log

A + makes only the contracts of a crate, for those above it. Crates that are named are done in that order. Contracts
take about 80 MB of disk each and are deleted as soon as no named crate needs them, so with little room name them
late: +aero-math +aero-jobs +aero-world +aero-script +aero-physics aero-mech +aero-nav aero-minds
"""
import atexit, concurrent.futures, os, re, shutil, subprocess, sys, tempfile, time
home = os.path.expanduser("~/engine-work")
engine = os.environ.get("ENGINE", home + "/now/engine")
kit, out, rattle = home + "/proof-kit", os.environ.get("OUT", home + "/proof-out"), home + "/sdk/rattle"
made = kit + "/bazel-out/k8-fastbuild/bin/external/rattle+"
threads, limit = os.environ.get("THREADS", "8"), os.environ.get("LIMIT", "600")
memory = os.environ.get("MEMORY", "10G")
level = ["--level", "12"]  # needs Linux 6.15
# What a step leaves behind is large and useless afterwards, so it goes to memory, not to the disk.
work = tempfile.mkdtemp(prefix="audit.")
atexit.register(shutil.rmtree, work, True)
os.makedirs(out, exist_ok=True)
subprocess.run(["btrfs", "property", "set", out, "compression", "zstd"], stderr=subprocess.DEVNULL)

needs = {}
for name in sorted(os.listdir(engine + "/crates")):
    text = open(f"{engine}/crates/{name}/Cargo.toml").read()
    part = re.search(r"^\[dependencies\]\n(.*?)(?=^\[|\Z)", text, re.S | re.M)
    needs[name] = re.findall(r"^(aero-[a-z0-9-]+)", part[1], re.M) if part else []

def below(name, seen=None):
    seen = [] if seen is None else seen
    for d in needs[name]:
        below(d, seen)
        if d not in seen: seen.append(d)
    return seen

logic = ["--threads", threads, "--logic-hashes", made + "/bazel/logic.hashes", "--checked-logic", made + "/bazel/checked_logic"]
for line in open(kit + "/logic.list"):
    logic += ["--logic", line.strip().replace(" ", "=", 1)]
for c in "core os access global alloc heap std".split():
    logic += ["--contracts", f"{made}/library/{c}/{c}.contracts"]

def step(name, step, log, more):
    ident = name.replace("-", "_")
    words = ["systemd-run", "--user", "--scope", "--quiet", "-p", f"MemoryMax={memory}", "-p", "MemorySwapMax=1G",
             "timeout", limit, rattle, step, "--crate-name", ident]
    if step != "typing":
        words += ["--edition", ident + "/2021", "--feature", ident + "/rattle"]
        for c in ("core", "std"):
            words += ["--interface", f"{made}/library/{c}/{c}.rti", "--codegen-interface", f"{made}/library/{c}/{c}.rtc"]
        # Only its own dependencies. With those further down, Rattle wants all of their contracts too.
        for d in needs[name]: words += ["--interface", f"{out}/{d}.rti", "--codegen-interface", f"{out}/{d}.rtc"]
    started = time.time()
    code = subprocess.run(words + more, cwd=kit, stdout=log, stderr=log).returncode
    # Every step starts without a cache, since an old one can make a false proof pass.
    subprocess.run(f"rm -rf {work}/{name}.*.cache", shell=True)
    return code, time.time() - started

def audit(name):
    root, base, temp = f"{engine}/crates/{name}/src/lib.rs", f"{out}/{name}", f"{work}/{name}"
    held = [w for d in needs[name] for w in ("--contracts", f"{out}/{d}.contracts")]
    with open(base + ".log", "w") as log:
        code, t = step(name, "interface", log, ["--output", base + ".rti", "--codegen-output", base + ".rtc", root])
        if code: return f"interface failed ({code})"
        code, t = step(name, "contracts", log, ["--output", temp + ".contracts", *logic, *held, "--untracked", root])
        if code: return f"contracts failed ({code}) after {t:.0f} s"
        for end in ("", ".below", ".layouts", ".records"):
            shutil.move(temp + ".contracts" + end, base + ".contracts" + end)
        # btrfs gives up compressing these by itself, though they shrink to a tenth.
        subprocess.run(["sync", base + ".contracts"])  # before that there is nothing to compress
        subprocess.run(["btrfs", "filesystem", "defragment", "-czstd", *level, base + ".contracts"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if name in only: return f"only its contracts, {t:.0f} s"
        given = [*logic, *held, "--contracts", base + ".contracts", "--untracked"]
        left_out, spots, spent = [], [], time.time()
        for turn in range(8):
            skip = [w for m in left_out for w in ("--unproved-module", m)]
            at = log.tell()
            code, t = step(name, "theorem", log, ["--output", temp + ".trial", *given, *skip, "--trial", root])
            log.flush(); text = open(base + ".log", "rb").read()[at:].decode(errors="replace")
            if code in (124, 137): return f"trial stopped after {t:.0f} s ({'time' if code == 124 else 'memory'}), left out: {' '.join(left_out) or 'nothing'}"
            if code == 0: break
            found = re.findall(r"^error: (.*)\n +--> \S+/src/(\S+?)\.rs:(\d+)", text, re.M)
            spots += [w for w in dict.fromkeys(f"{f}.rs:{l}" for _, f, l in found) if w not in spots]
            if not found: return f"NOT CHECKED, exit {code}: " + (re.findall(r"^error.*", text, re.M) or ["nothing said"])[0][:150]
            new = {re.sub(r"/(mod|lib)$", "", f).replace("/", "::") for _, f, _ in found} - set(left_out) - {"lib", "main"}
            if not new: return f"NOT PROVED: {len(spots)} spots: {' '.join(spots[:12])}"
            left_out += sorted(new)
        else: return f"NOT PROVED: {len(spots)} spots, tried without {' '.join(left_out)}"
        if left_out: return f"SAFE EXCEPT {' '.join(left_out)} ({len(spots)} spots), {time.time() - spent:.0f} s"
        code, t2 = step(name, "theorem", log, ["--output", temp + ".theorem", *given, root])
        if code: return f"trial passed, theorem failed ({code})"
        # This step wants to see the types of all the crates further down, though mostly it does without.
        far = [w for d in below(name) if d not in needs[name] and os.path.exists(f"{out}/{d}.contracts") for w in ("--contracts", f"{out}/{d}.contracts")]
        code, t3 = step(name, "typing", log, ["--output", temp + ".typing", *logic, *held, *far, temp + ".theorem"])
        return f"PROVED SAFE in {t + t2 + t3:.0f} s" if code == 0 else f"theorem passed, typing failed ({code})"

def tidy(name):
    subprocess.run(f"rm -rf {work}/{name}.*", shell=True)

def one(name):
    if shutil.disk_usage(out).free < 0.9e9: return "skipped, the disk is nearly full"
    missing = [d for d in needs[name] if not os.path.exists(f"{out}/{d}.contracts")]
    if missing: return "skipped, no contracts of " + " ".join(missing)
    try: return audit(name)
    finally: tidy(name)

only = {a[1:] for a in sys.argv[1:] if a[0] == "+"}
wanted = [a.lstrip("+") for a in sys.argv[1:]] or sorted(needs, key=lambda n: (len(below(n)), n))
at_once = int(os.environ.get("AT_ONCE", "1"))
done, running = set(), {}
with concurrent.futures.ThreadPoolExecutor(at_once) as pool:
    while len(done) < len(wanted):
        for name in wanted:
            if len(running) < at_once and name not in done and name not in running and not any(d in wanted and d not in done for d in below(name)):
                running[name] = pool.submit(one, name)
        concurrent.futures.wait(running.values(), return_when="FIRST_COMPLETED")
        for name in [n for n, f in running.items() if f.done()]:
            print(f"{name:14}", running.pop(name).result(), flush=True); done.add(name)
            # 300 to 600 MB each: gone as soon as no crate that is still to come needs them.
            for d in needs:
                if d not in running and (d in done or d not in wanted) and not os.environ.get("KEEP") and not any(d in needs[n] for n in wanted if n not in done):
                    subprocess.run(["rm", "-f", f"{out}/{d}.contracts", f"{out}/{d}.contracts.below", f"{out}/{d}.contracts.records"])
