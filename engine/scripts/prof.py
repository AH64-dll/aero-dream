#!/usr/bin/env python3
"""Where a program spends its time: prof.py [-l] [-n ROWS] [-p PID SECONDS | COMMAND...]
Counts by function (with what is inlined), or with -l by line. Samples every thread and what it starts, user code only.
Then by thread. Where the processor doesn't count cycles, as in a virtual machine, its clock is taken instead."""
import ctypes, mmap, os, struct, subprocess, sys, time, collections, signal, re
a = sys.argv[1:]; by_line = '-l' in a and a.index('-l') < 3
if by_line: a.remove('-l')
rows = 25
if a[0] == '-n': rows = int(a[1]); a = a[2:]
libc = ctypes.CDLL(None, use_errno=True)
CLOCK = [0]
def attr(on_exec):
    # type cycles, size, config, freq, sample_type IP|TID, read_format, flags
    flags = (int(on_exec) << 0) | (1 << 1) | (1 << 5) | (1 << 6) | (1 << 10) | ((1 << 12) if on_exec else 0)
    b = struct.pack('IIQQQQQ', CLOCK[0], 128, 0, 1999, 1 | 2, 0, flags)
    return ctypes.create_string_buffer(b.ljust(128, b'\0'), 128)
def opened(pid, on_exec):
    out = []
    for cpu in range(os.cpu_count()):
        fd = libc.syscall(298, attr(on_exec), pid, cpu, -1, 0)
        if fd < 0 and ctypes.get_errno() == 2 and not CLOCK[0]:
            CLOCK[0] = 1; return opened(pid, on_exec)
        if fd < 0: raise OSError(ctypes.get_errno(), 'perf_event_open')
        out.append((fd, mmap.mmap(fd, 4096 * 65)))
    return out
maps = {}
def read_maps(pid, of=None):
    try:
        for l in open(f'/proc/{pid}/maps'):
            f = l.split(None, 5)
            if len(f) == 6 and 'x' in f[1] and f[5].startswith('/'):
                s, e = (int(v, 16) for v in f[0].split('-')); maps[(of or pid, s, e)] = (int(f[2], 16), f[5].strip())
    except PermissionError:
        # A game doesn't let others look into it, but its guard, which it is a fork of, does.
        if not of: read_maps(int(re.search(r'PPid:\s*(\d+)', open(f'/proc/{pid}/status').read())[1]), pid)
    except OSError: pass
threads = collections.Counter(); names_of = {}
ips = collections.Counter(); tails = {}; pids = set()
def drain(rings):
    for fd, m in rings:
        head = struct.unpack_from('Q', m, 1024)[0]; tail = tails.get(fd, 0)
        def at(p, n):
            p %= 65536 * 4; d = m[4096 + p:4096 + min(p + n, 65536 * 4)]
            return d + m[4096:4096 + n - len(d)]
        while tail < head:
            kind, _, size = struct.unpack('IHH', at(tail, 8))
            if size == 0: break
            if kind == 9:
                ip, pid, tid = struct.unpack('QII', at(tail + 8, 16)); ips[(pid, ip)] += 1; pids.add(pid)
                if tid not in names_of:
                    try: names_of[tid] = open(f'/proc/{pid}/task/{tid}/comm').read().strip()
                    except OSError: names_of[tid] = '?'
                threads[names_of[tid]] += 1
            tail += size
        tails[fd] = tail; struct.pack_into('Q', m, 1032, tail)
if a[0] == '-p':
    pid = int(a[1]); rings = []
    for t in os.listdir(f'/proc/{pid}/task'):
        try: rings += opened(int(t), False)
        except ProcessLookupError: pass  # that thread has ended meanwhile
    end = time.time() + float(a[2])
    while time.time() < end: time.sleep(0.05); drain(rings)
    read_maps(pid)
else:
    r, w = os.pipe(); pid = os.fork()
    if pid == 0:
        os.read(r, 1); os.dup2(2, 1); os.execvp(a[0], a)
    rings = opened(pid, True); os.write(w, b'x')
    looks = 0
    while os.waitpid(pid, os.WNOHANG)[0] == 0: drain(rings); time.sleep(0.02); looks += 1; [read_maps(p) for p in list(pids) if looks % 10 == 1]
    drain(rings)
total = sum(ips.values()); files = collections.defaultdict(list); made = 0
for (pid, ip), n in ips.items():
    for (p, s, e), (off, f) in maps.items():
        if p == pid and s <= ip < e: files[f].append((ip - s + off, n)); break
    else: made += n
def to_virtual(f):
    out = []
    for l in subprocess.run(['readelf', '-lW', f], capture_output=True, text=True).stdout.splitlines():
        p = l.split()
        if p and p[0] == 'LOAD': out.append((int(p[1], 16), int(p[2], 16), int(p[4], 16)))
    return lambda o: next((o - a + v for a, v, z in out if a <= o < a + z), o)
own, whole = collections.Counter(), collections.Counter()
if made: own['code made at run time, such as shaders on a processor'] = made
short = lambda s: re.sub(r'::h[0-9a-f]{16}$', '', s)
for f, all in files.items():
    if not os.path.exists(f): own[os.path.basename(f)] += sum(n for _, n in all); continue
    v = to_virtual(f)
    q = subprocess.run(['addr2line', '-Cfiape', f], input='\n'.join(hex(v(o)) for o, _ in all), capture_output=True, text=True).stdout
    blocks = re.split(r'(?m)^0x[0-9a-f]+: ', q)[1:]
    for (_, n), b in zip(all, blocks):
        frames = [re.sub(r'^\s*\(inlined by\) ', '', l) for l in b.strip().splitlines()]
        parts = [(x.rsplit(' at ', 1) + ['?'])[:2] for x in frames]
        names = [short(p[0]) if p[0] != '??' else os.path.basename(f) for p in parts]
        at = lambda p: '/'.join(p[1].split(' (')[0].split('/')[-2:])
        engine = next((p for p in parts if '/crates/' in p[1] and '/aero-math/' not in p[1]), parts[0])
        own[at(engine) if by_line else names[0]] += n
        for x in set(names[1:]) if not by_line else (): whole[x] += n
print(f'{total} samples')
for k, n in own.most_common(rows): print(f'{100 * n / total:5.1f}%  {k[:110]}')
if whole:
    print('with what is inlined into them:')
    for k, n in whole.most_common(12): print(f'{100 * n / total:5.1f}%  {k[:110]}')
print('by thread: ' + ', '.join(f'{k} {100 * n / total:.1f}%' for k, n in threads.most_common(12)))
