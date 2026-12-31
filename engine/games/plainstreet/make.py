#!/usr/bin/env python3
"""Writes start.aero: a street to measure the plain way of drawing with (see notes/plain.md).
House fronts, props and rails stand still, 24 toys of 15 shells walk about, and there are effects, marks and words."""
import random
from pathlib import Path
random.seed(7)
out = []
def add(line): out.append(line)
add('# Made by make.py. A street in which everything is that a level of a game has, for measuring.')
add('add sky sky hour=15.5 clouds=0.35 wind=3,0,1 fog=260 fog_color=0.93,0.82,0.7')
add('add mood look bands=3 line=1.5 saturation=1.12 contrast=1.05 bloom=0.35 vignette=0.12')
add('add prefs graphics lasting')
add('add ground place position=0,-0.5,0 scale=26,1,400 model shape=box tint=0.42,0.36,0.31 body kind=still')
for side in (-1, 1):
    add(f'add walk{"lr"[side > 0]} place position={side * 7.2},0.08,0 scale=2.4,0.16,400 model shape=box tint=0.62,0.56,0.48 body kind=still')
FRONTS = [
    'box 6 {h} 4 bevel 0.04 mat plaster {c} | plus box 1.2 1.5 0.2 bevel 0.03 at 0 0 2 repeat grid 3 {n} 1 1.9 2.7 0 mat wood | plus box 1.5 0.12 0.5 bevel 0.02 at 0 -0.85 2.1 repeat grid 3 {n} 1 1.9 2.7 0 mat stone',
    'box 6 {h} 4 bevel 0.05 mat brick {c} | plus box 1.7 0.14 0.9 bevel 0.03 at 0 -0.9 2.3 repeat grid 2 {n} 1 2.7 2.7 0 mat stone | plus cylinder 0.02 0.8 segs 6 at 0 -0.45 2.7 repeat grid 14 {n} 1 0.4 2.7 0 mat steel | plus box 1.1 1.8 0.16 bevel 0.03 at 0 0 2 repeat grid 2 {n} 1 2.7 2.7 0 mat wood',
]
COLORS = ['0.93 0.75 0.52', '0.86 0.52 0.38', '0.72 0.80 0.70', '0.95 0.88 0.72', '0.62 0.70 0.82', '0.90 0.62 0.55']
shapes = []
for k in range(6):
    n = 2 + k % 3
    shapes.append((n * 2.7 + 0.8, FRONTS[k % 2].format(h=n * 2.7 + 0.8, n=n, c='')))
def tint(c): return ','.join(c.split())
for i in range(40):
    side, z = (-1 if i % 2 else 1), -(i // 2) * 6.2 + 14
    h, words = shapes[random.randrange(6)]
    add(f'add house-{i} place position={side * 10.6},{h / 2:.2f},{z:.1f} rotation={-90 if side > 0 else 90} model shape="{words}" tint={tint(random.choice(COLORS))},1 body kind=still')
PROPS = [
    ('crate', 'box 0.8 0.8 0.8 bevel 0.03 mat wood | plus box 0.9 0.1 0.1 bevel 0.02 at 0 0.35 0.4 repeat grid 1 2 2 0 0.7 0.8', 0.4),
    ('barrel', 'cylinder 0.32 0.9 segs 24 mat steel | plus torus 0.33 0.03 repeat line 3 0 0.28 0', 0.45),
    ('bin', 'cylinder 0.28 0.8 segs 20 mat steel | plus sphere 0.29 subdiv 3 scale 1 0.4 1 at 0 0.4 0', 0.4),
    ('stool', 'cylinder 0.25 0.06 segs 20 at 0 0.2 0 mat wood | plus cylinder 0.02 0.45 segs 8 repeat ring 4 0.18', 0.23),
    ('pot', 'sphere 0.3 subdiv 3 scale 1 0.8 1 mat clay | plus torus 0.18 0.04 at 0 0.22 0', 0.25),
    ('post', 'cylinder 0.05 3.4 segs 10 mat steel | plus sphere 0.16 subdiv 2 at 0 1.75 0 | plus box 0.3 0.05 0.3 bevel 0.01 at 0 1.55 0', 1.7),
]
for i in range(190):
    name, words, up = PROPS[random.randrange(len(PROPS))]
    side = random.choice((-1, 1))
    x, z = side * random.uniform(6.3, 8.2), random.uniform(-105, 12)
    c = random.choice(COLORS)
    add(f'add {name}-{i} place position={x:.2f},{0.16 + up:.2f},{z:.2f} rotation={random.randrange(360)} model shape="{words}" tint={tint(c)},1')
for i in range(20):
    add(f'add rail-{i} place position={(-1) ** i * 2.5},0.45,{-i * 5.5 + 2:.1f} model shape="cylinder 0.04 4 segs 10 rot 90 0 0 mat steel | plus cylinder 0.035 0.45 segs 8 at 0 -0.22 -1.6 repeat line 2 0 0 3.2" tint=0.85,0.3,0.2,1')
# Fifteen shells each, as the toys of the game have.
SHELLS = [('head', 'sphere 0.2 subdiv 3', 0, 1.55, 0), ('hair', 'sphere 0.21 subdiv 3 scale 1 0.6 1', 0, 1.65, 0.02), ('torso', 'box 0.44 0.5 0.26 bevel 0.08 segs 3', 0, 1.15, 0),
    ('hips', 'box 0.36 0.2 0.24 bevel 0.07 segs 3', 0, 0.82, 0), ('chain', 'torus 0.13 0.015', 0, 1.32, -0.13), ('glasses', 'box 0.3 0.08 0.05 bevel 0.02', 0, 1.58, -0.19)]
for s in (-1, 1):
    SHELLS += [(f'arm{s}', 'capsule 0.06 0.3', s * 0.29, 1.2, 0), (f'fore{s}', 'capsule 0.055 0.3', s * 0.31, 0.9, -0.04), (f'leg{s}', 'capsule 0.085 0.36', s * 0.1, 0.58, 0), (f'shin{s}', 'capsule 0.07 0.34', s * 0.1, 0.25, 0)]
SHELLS += [('bag', 'box 0.3 0.34 0.14 bevel 0.05 segs 2', 0, 1.15, 0.2)]
SKIN = ['0.75,0.5,0.35,1', '0.9,0.68,0.5,1', '0.5,0.32,0.22,1']
CLOTH = ['0.8,0.15,0.12,1', '0.1,0.35,0.7,1', '0.95,0.75,0.1,1', '0.15,0.6,0.3,1', '0.6,0.2,0.6,1']
for t in range(24):
    x, z = random.uniform(-5, 5), random.uniform(-32, 1)
    a, long = random.randrange(360), random.uniform(3, 7)
    dx = random.uniform(-2, 2)
    add(f'add toy-{t} place position={x:.2f},0,{z:.2f} rotation={a} tween keys="0 place.position={x:.2f},0,{z:.2f} place.rotation={a}; {long:.1f} place.position={x + dx:.2f},0.3,{z - 2:.2f} place.rotation={a + 150}" repeat=2')
    skin, cloth, dark = random.choice(SKIN), random.choice(CLOTH), random.choice(CLOTH)
    for name, words, px, py, pz in SHELLS:
        c = skin if name in ('head', 'fore-1', 'fore1') else '0.05,0.04,0.04,1' if name in ('hair', 'glasses') else '0.95,0.7,0.2,1' if name == 'chain' else dark if name[:2] in ('le', 'sh', 'hi') else cloth
        add(f'add toy-{t}-{name} place parent=toy-{t} position={px},{py},{pz} model shape="{words}" tint={c}')
add('add ann place position=0.8,1,2.5 rotation=170 woman')
for i in range(10):
    kind = ['fire', 'smoke', 'sparks', 'spray', 'dust'][i % 5]
    color = ' color=0.5,0.02,0.02' if kind == 'spray' else ''
    add(f'add fx-{i} place position={(-1) ** i * (3 + i % 3)},0.4,{-3 - i * 3} effect kind={kind}{color}')
for i in range(60):
    add(f'add mark-{i} place position={random.uniform(-6, 6):.2f},0.01,{random.uniform(-32, 3):.2f} rotation={random.randrange(360)},-90 mark kind={random.choice(["splat", "soot", "splat"])} size={random.uniform(0.5, 1.8):.2f} color=0.35,0.02,0.02')
add('add score label text="SCORE 128,450   x12" screen=1 size=0.05 place position=0.02,0.05,0')
add('add combo label text="KICKFLIP + MANUAL + GRIND" screen=1 size=0.04 place position=0.02,0.9,0')
add('add eye place position=0,2.3,7.5 rotation=0,-9 camera angle=62 tween keys="0 place.position=-1,2.3,7.5; 12 place.position=1,2.5,-7 linear" repeat=2')
Path(__file__).with_name('start.aero').write_text('\n'.join(out) + '\n')
print(len(out), 'things')
