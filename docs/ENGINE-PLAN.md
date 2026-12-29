# Engine plan

Written as a proposal on 25 December 2026. What has become of it is in the next section; the rest is the plan as it was, so where a table below says "today" it means that day.

## 0. Where it stands, 29 December 2026

The Windows and the Linux version, which had gone separate ways on 25 December, are one again. New since the table below:
the whole engine, its editor and finished games on Windows; a way to draw without mesh shaders; blended clips, states, bent
sprites, screens in the world, a ray question and songs on the beat for games; reports of crashes; an installer, archives,
and documents for people (`README.md`, `engine/guide`).

Making environments with an agent became a part of the engine on 29 December (`engine/guide/ENVIRONMENTS.md`): a recipe
of named objects, with buildings, slabs, copies and spreads that find their place on the ground; `places` for what floats
or has sunk in; `explain` and `review --part` for why a pixel looks as it does; `motion` for how somebody moves, in
numbers; pictures of a view that are the same each time; films straight to mp4 and a comparison with a reference.

Steps 0 to 8 are built and run, in about 205,000 lines of our own in 35 crates. Step 9, kits and games, waits for a decision.

| # | Step | Gate | |
|---|---|---|---|
| 0 | Proof of concept | A cluster-drawn mesh on both GPUs, on Wayland | met |
| 1 | Base and world | 100,000 moving entities under 1 ms a tick; new fields without a restart; a crash loses under a second | met: 0.9 ms, checkpoints in shared memory |
| 2 | Live link | An agent finishes the existing campaign through sight only | the link, the player role, replays and the token test are there. The old campaign was never moved over, so this gate was not tried |
| 3 | Renderer core | The old scenes look as good and run faster on both GPUs | met |
| 4 | Physics and animation | 5,000 falling boxes stay stable; a character runs, jumps, climbs stairs, becomes a ragdoll | met: 2.6 ms while they fall |
| 5 | Audio, UI, motion graphics, particles | A menu, HUD and short cinematic made through the link | met: six shots after a film, 15 s |
| 6 | Beauty | Full quality inside the frame budget | met on the RTX 4050. On the small Radeon only by drawing fewer pixels |
| 7 | 2D, 2.5D, navigation, streaming | Three tiny games | scenes of each kind run as tests. They are scenes, not games |
| 8 | Replace borrowed parts | Same results | met: shader compiler, windows on Wayland, sound output, codecs, fonts, hashes. X11 still goes through SDL |

Milliseconds of the GPU in the test scenes while somebody plays them, every one with ray-traced light: RTX 4050 at 1920x1080 4 to 10, Radeon 760M at 960x540 5 to 10, and 17 in `hills` (a forest with a meadow). `look rate=60` draws fewer pixels where that isn't enough, and then half of the rays.

### Measured against Godot 4.8

The same three scenes in both, on the RTX 4050 laptop at 1920x1080. Milliseconds of a frame, smaller is better. Ours always draws with ray-traced light. "Full" is Godot with SDFGI, SSAO, SSR and TAA.

| Scene | Godot plain | Godot full | Aero |
|---|---|---|---|
| 40,000 separate blocks | graphics 3.8, processor 10.8 | graphics 5.8, processor 11.9 | graphics 4.9, processor 0.5 |
| 1,024 statues of 504,000 triangles each | graphics 18.7 | graphics 21.6 | graphics 8.0, processor 0.8 |
| 4,000 boxes falling on a heap (Godot with Jolt) | physics 8.4 to 15.8, worst 19.8 | | physics 2.6, worst 5.8 |

Read it with care: one laptop, three simple scenes, and Godot's physics number includes copying the places to its nodes. In a scene with few things, plain Godot needs less of the graphics chip than we do.

What was planned and is **not** there:

- The comparison with Unreal. Until somebody measures it, nobody should say that this engine is faster than Unreal.
- Proofs with Rattle that code gives the right answers. That it is memory safe is proved for 21 of 35 crates, and for most of the others except at named places (`.claude/skills/rattle-proofs/RESULTS.md`).
- 90 files are longer than 500 lines.
- Mac, phones and consoles.
- A try on a real graphics card without mesh shaders.
- Other things that are known to be weak: a forest on the small Radeon, and in network play figures in flat worlds answer a round trip later.

## 1. The goal

A small, very fast engine for 3D, 2.5D and 2D games that AI agents can build with, change and play **while it runs**. We write the engine ourselves in Rattle. Games are written in plain Rust.

"Best optimized" has to be something we can lose, so it means three numbers that every change is measured against:

| Measure | Target | Today |
|---|---|---|
| Frame time, 1080p, full quality, RTX 4050 laptop | 16.6 ms or less, 1% worst frames under 20 ms | 4 to 13 ms in the test scenes (18.1 ms in the old atrium) |
| Frame time, 1080p output, integrated Radeon 760M | 16.6 ms or less, at a lower internal resolution | 5 to 12 ms at 960x540, a forest 24 ms (42.2 ms in the old atrium) |
| Agent edit to visible result | data 10 ms, script 0.5 s, shader 0.1 s, asset 1 s | data 7 ms, script 0.4 s, shader 0.2 s, new model 1.2 s (0.2 s if seen before), all without a restart |

The first comparison with Godot is in section 0. We don't claim to beat Unreal before the same scenes were measured there.

## 2. What we checked first

| Question | Result |
|---|---|
| Can Rattle drive Vulkan? | Yes. A Rattle probe created an instance, listed both GPUs and called functions looked up at run time. It has not drawn a picture yet. |
| Do both GPUs have the modern features? | Both report mesh shaders, ray queries, descriptor heaps, shader objects and 64-bit image atomics. |
| Is Rattle's maths fast? | Moving 16,384 bodies: Rattle 1.5 us, Rust 1.6 us (AVX2) or 3.4 us (default). 4,096 matrix products: Rattle 25 us, Rust 14 us (AVX2) or 18 us (default). So hot maths needs hand-written vectors. |
| Do threads work? | Yes. 1M bodies: 179 us on 1 thread, 124 us on 6 newly started ones. That poor gain is why we need a permanent worker pool and cache-sized blocks. |
| Do plain `.rs` scripts work? | Rattle compiles all 16 gameplay files as `.rs`. Rust-built scripts run in the Rattle host and play identically. |
| Is there a newer Rattle? | No. The public repository is still at our version, and its README says it is not maintained. |

### Rattle's limits, and what we do about them

| Limit | Our answer |
|---|---|
| Only 64-bit x86 Linux | All engine code also builds with normal Rust. That is the road to Windows and other targets. CI builds both. |
| Unmaintained preview | Pin it, keep two backups of the built toolchain, and keep the Rust build working. |
| A panic ends the process | Test scripts in a second process first, keep snapshots, and restart from the last good tick (section 5). |
| Generic code is compiled once and can be slower | Hot loops use concrete types. We check them with benchmarks. |
| No inline assembly in `.rs`/Rust mode, no `static mut`, no unions | Vector types, one owned engine context, and byte buffers for the few Vulkan unions. |
| No line numbers in debug information | Our own profiler zones, crash notes and state dumps. |
| No package manager | Fits the goal: we write our own libraries. |

## 3. What "make everything ourselves" covers

**We write:** renderer, shader compiler, maths, memory, jobs, physics, animation, audio, UI, text, file importers, compression, hashing, particles, navigation, networking, profiler, build watcher and live link.

**We cannot replace, only call:** the Linux kernel, the GPU driver through Vulkan, and the desktop's display and sound servers.

**We borrow first and replace later:** SDL2 (now only for desktops without Wayland, if it is there: windows, keyboard, mouse, pads and sound are our own), OpenSSL (hashing), zlib, and `glslang` as a development-only shader compiler. Each sits behind one small file of ours, so replacing it touches nothing else. A borrowed tool is also how we check that our own version gives correct answers.

**Rule:** we study published techniques freely, write our own code, and check licences before copying anything.

## 4. The shape

```
 agents ── aero (one tool) ─┐            people ── keyboard, pad, mouse
                            ▼                          ▼
 ┌───────────────────────── engine/ (Rattle) ─────────────────────────┐
 │ L4 live     link · hot reload · snapshots · replay · profiler       │
 │ L3 systems  render  physics  animation  audio  ui  nav  fx  net     │
 │ L2 world    entities · schema · events · time · scenes · streaming  │
 │ L1 base     jobs · memory · maths · files · assets · serialise      │
 │ L0 system   Vulkan · window · input · sound out · threads           │
 └───────────────▲──────────────────────────────────▲─────────────────┘
        kits/ (Rust libraries, LATER)        games/<name>/ (LATER)
        combat, inventory, dialogue...       scripts, levels, values, assets
```

Rules that keep it fast and easy to change:

1. A layer only uses layers below it. Systems never call each other. They meet through the world and events.
2. No memory allocation during a frame. Each frame has a scratch arena that is reset at the end.
3. The world is stored as tables of plain numbers, side by side, not as objects that point to each other.
4. The simulation runs at a fixed 60 ticks a second and gives the same result from the same inputs. Rendering runs at any rate and blends between ticks.
5. The GPU decides what to draw. The CPU's cost should not grow with the number of objects on screen.
6. Every system has a time budget, a benchmark scene, an off switch and paths in the live link. Otherwise it isn't finished.
7. No file over about 500 lines, no line over 100 characters, one job per file. Agents pay for every line they read.

## 5. The world: the most important design

Everything else depends on this, so it is built first.

**Entities and components.** An entity is a number. A component is a named table row, such as `transform`, `body` or `mesh`. Queries walk whole tables in order.

**Schema.** Every component registers its name, fields, types, defaults, limits and one line of help. That one list gives us saving, loading, the live link, undo, networking and agent help, with no extra code per component.

**Adding fields while running.** When a script declares a new field, the engine builds the new table, copies the old rows, fills in the default and swaps it between two ticks. This removes today's restart.

**Scripts.** A script module exports a few C functions and declares which tables it reads and writes. It receives direct pointers to those tables. Today each tick converts the whole state to JSON and back (about 35 us for a tiny game), which would not survive a large world.

**Surviving crashes.** The world lives in shared memory, owned by a small supervisor. A new script first runs in a second process on a copy of the world. If the live game still dies, the supervisor starts it again at the last good tick.

**Record and replay.** We store inputs plus occasional snapshots. That gives rewind, bug reports, exact regression tests, and proof of how an agent finished a level.

## 6. The live link

### One tool, one address for everything

Agents get **one** tool called `aero`. It takes short text commands, several per call. Everything in the engine has a path, like files in folders:

```
/world/player.health        /world/door-3/transform.pos
/render/bloom.strength      /assets/robot.glb
/perf/gpu                   /code/build
/log/errors                 /schema/body
```

| Command | Does |
|---|---|
| `ls PATH`, `find WORDS` | list or search, short results |
| `get PATH..` / `set PATH=VALUE..` | read or change anything |
| `add TYPE at PATH ..` / `del PATH` | create or remove entities, components, lights |
| `import FILE [as NAME]` | bring in a file, convert it, report size and problems |
| `shot [CAMERA] [SIZE] [boxes]` | a picture, small by default |
| `play ..` | control the game as a player (below) |
| `try { .. }` | run commands on a copy and report only what differs |
| `undo`, `save`, `load` | history and snapshots |
| `wait code` | the verdict on a script or shader that was just saved |
| `help PATH` | the fields, limits and one example for that path only |

This reaches everywhere because new systems add **paths, not tools**. A new system costs an agent nothing until it asks about it. Scripts and shaders are edited as ordinary files, which agents already do well.

### Token rules

| Rule | Why |
|---|---|
| Tool definition under 300 tokens. Today's six tools are 3 KB+ of text. | It is paid for in every conversation. |
| Plain short lines, not JSON | No repeated quotes and keys |
| Replies default to 200 tokens or less, then `+42 more` | A big world can't flood the agent |
| After the first look, send only what changed | Most of the world didn't |
| Whole numbers and short ids: `door-3 4.2m left closed` | Long decimals waste tokens |
| Errors give the fix: `no field 'helth', did you mean health` | Saves a second round trip |
| Pictures only on request, 512 px by default | They cost far more than text |
| A guide of one page, `AGENTS.md`, and no separate skills | Everything else is behind `help` |

A fixed set of 20 agent tasks measures tokens, calls and success. A change to the link that makes these worse is not merged.

### Really playing the game

Two roles, kept apart:

- **Builder** sees and changes everything.
- **Player** gets only what a person would get. It has no hidden positions, no map of unseen rooms, no values that aren't on screen, and it cannot `set`. It moves through the same virtual controller that a person uses.

The renderer already knows which object owns each pixel (section 7). So the player's view is exact and nearly free: what is truly visible, how big it looks and where.

```
> play forward 2s ; look left 30 ; until see door or hurt
t=812 hp 80 stamina 40 | see: door-3 ahead 4m, guard right 7m facing away
heard: footsteps behind | stopped: see door
```

An AI model needs seconds to think and a fight needs milliseconds, so there are three ways to run time:

| Mode | What happens | Used for |
|---|---|---|
| `step` | the game waits while the agent thinks | learning a level, puzzles, story |
| `slow` | the game runs at a fraction of normal speed | movement and timing |
| `real` | full speed, with standing orders such as `when guard attacks: dodge back` | honest difficulty tests |

Every run reports its mode, so a win in `step` is never presented as a win at full speed. Each run is recorded, and a person can watch it or take over the controller. After a run, the agent reports where it got stuck, died, waited or got lost, which is what tells us whether a level is fun or broken.

### Several agents at once

- An agent can claim a path, such as `/world/station`. Others can read it but not change it.
- Edits name the version they were based on. A clash is refused with the current value.
- Each agent can have its own hidden copy of the game for testing, so nobody disturbs the person playing.
- The link is local only, exists only in development builds, and is absent from shipped games.

## 7. The renderer

New, on Vulkan 1.4. The OpenGL renderer stays until the new one shows the same five scenes at least as well.

### How a frame works

1. **Cull on the GPU.** Meshes are cut into small clusters of triangles. The GPU skips clusters that are off screen, facing away or hidden, in two passes based on what was visible last frame.
2. **Visibility buffer.** First we store only which triangle owns each pixel. Materials are then shaded once per visible pixel, so dense scenes don't pay for hidden surfaces. It also gives agents exact visibility.
3. **Lighting.** Clustered lights, cached virtual shadow maps for the sun and important lights.
4. **Bounced light.** Light probes updated by a few ray queries per frame, refined by screen-space tracing. Without ray tracing hardware, probes are updated more slowly or baked.
5. **Reflections.** Screen-space first, then ray queries, then probes.
6. **Air and transparency.** Volumetric fog, particles, glass, water.
7. **Rebuild the image.** Our own temporal upscaler, so we can render fewer pixels and show a sharp picture.
8. **Finish.** Exposure, bloom, depth of field, motion blur, colour grading, UI.

A **frame graph** describes each pass by what it reads and writes. The engine then orders passes, reuses memory and handles synchronisation. Agents can see, time and switch off each pass by path.

### Frame budget on the RTX 4050 at 1080p (a target, not a measurement)

| Part | ms | | Part | ms |
|---|---|---|---|---|
| Culling and visibility | 2.0 | | Reflections | 1.5 |
| Shadows | 2.0 | | Fog, particles, water | 1.5 |
| Materials and direct light | 2.5 | | Upscaling | 1.5 |
| Bounced light | 2.5 | | Finish and UI | 1.5 |
| | | | **Total** (1.6 ms spare) | **15.0** |

Four quality levels use the same art. An automatic governor lowers internal resolution first, then bounced light, to hold the frame rate.

### Everything the renderer needs

- **Materials:** physically based, layered, skin, hair, cloth, foliage, glass, clear coat, emissive, decals, toon and other stylised looks
- **Worlds:** terrain, foliage in wind, sky, clouds, weather, day and night, water, very large maps with streaming
- **Motion:** GPU skinning, facial shapes, cloth, trails, GPU particles
- **2D and 2.5D:** batched sprites, sprite sheets, tile maps, 2D lights and shadows, parallax, pixel-perfect mode, 2D characters in 3D worlds. These use the same frame graph, with the 3D passes off.
- **Text and vector shapes:** sharp at every size, including right-to-left and joined scripts such as Arabic

### Shaders

Shaders are written in GLSL, which AI models know well. Stage 1 uses `glslang` in development only. Stage 2 is our own compiler from the part of GLSL that we use to SPIR-V, checked against `glslang` on every shader. Saved shaders swap in while the game runs, and a broken one keeps the old version on screen.

## 8. The other systems

| System | Design | Must include |
|---|---|---|
| **Jobs** | One permanent worker per core, small tasks, work stealing | frame dependency graph, no locks in hot paths |
| **Memory** | Arenas for frames, pools for tables | budgets per system, leak report |
| **Maths** | Our own vectors, with a Rattle and a Rust version behind one interface | matrices, rotations, noise, curves, repeatable random numbers |
| **Physics** | Soft-step solver, contacts coloured into independent groups, solved 8 at a time | shapes, joints, continuous collision, sleeping, ray and shape casts, triggers, character controller, ragdolls, vehicles, ropes, cloth, buoyancy, breakable objects, separate 2D mode |
| **Animation** | Compressed clips evaluated in batches | blending, layers, state graphs, root motion, foot and hand placement, look-at, events, motion matching, 2D skeletons |
| **Audio** | Our own mixer on its own thread, never blocked by the game | 3D position, walls that muffle, reverb, music layers that follow the action, streaming, effects, synthesised sounds, ducking for speech |
| **Input** | Actions, not keys | keyboard, mouse, pads, touch later, rebinding, buffering, vibration, agent controller |
| **UI and motion graphics** | Layout tree plus a timeline | animated text and shapes, easing, transitions, menus, HUD, in-world screens, pad navigation, subtitles |
| **Cinematics** | The same timeline for cameras, animation, sound and events | cuts, camera rails, shake, export to video |
| **Navigation and AI** | Walkable map built from the level, rebuilt in parts | paths, crowds, avoidance, sight and hearing, behaviour trees |
| **Effects** | Particle graphs on the GPU | collisions, ribbons, lights, destruction dust, pooling |
| **Assets** | Drop a file in a folder and it is converted, cached and swapped live | glTF/GLB, PNG, JPEG, HDR, WAV, OGG, TTF/OTF; automatic detail levels, clusters, texture compression; clear errors |
| **World building** | Prefabs, layers, procedural placement | terrain tools, scatter rules, level streaming |
| **Saving** | From the schema | versions, upgrades, damage check, several slots |
| **Networking** | Built. Only button presses are sent, and every computer works out the same game | whole state for who joins, for edits and after a mismatch; finds games in the same network; each player with own figure, camera, menus and settings. A guest sees its own steps and turns at once, as far as `mover` makes them |
| **Profiler** | Zones on CPU and GPU, always compiled into development builds | history, budgets, "what got slower since the last build" |

Combat is split on purpose. The **engine** supplies hit shapes, sweeps, animation events, input buffering, hit pause and camera shake. The **rules** (damage, combos, weapons) belong in a kit, because every game wants different ones.

## 9. Space kept for games

Not built now. The engine only promises these things to them:

```
kits/     reusable Rust libraries: combat, inventory, quests, dialogue, AI types
games/    one folder per game: scripts/ levels/ values/ assets/ game.toml
```

- Kits and games use only the public script interface, never engine internals.
- Levels and values are readable text in source, and fast binary when shipped.
- Aero Dream becomes the first folder in `games/`. If the engine can't run it without special cases, the engine is wrong.
- Three tiny games guard the "any idea" goal: a 3D arena, a 2D platformer and a 2.5D side-scroller. They are test pieces of a few hundred lines each.

## 10. Quality checks

- **Correct:** unit tests, comparisons with borrowed tools, and replays that must end in exactly the same state
- **Looks right:** fixed camera pictures, compared automatically and shown to a person when they change
- **Fast:** benchmark scenes on both GPUs. A change that is over 3% slower needs a reason.
- **Agent-friendly:** the 20-task token test
- **Both compilers:** every change builds with Rattle and with Rust
- **Proofs:** Rattle can prove code correct. That is expensive, so we use it only where a mistake is worst and the code is small: memory pools, the job queue, table migration and file parsers. What is proved today is in section 0.

## 11. Build order

Each step ends with something that runs, and its gate must pass before the next.

| # | Step | Gate |
|---|---|---|
| 0 | **Safety and proof of concept.** Back up the toolchain and repository. Rattle opens a window, draws with Vulkan mesh shaders and swaps a shader live. | A moving cluster-drawn mesh on both GPUs, on Wayland |
| 1 | **Base and world.** Maths, memory, jobs, tables, schema, shared memory, script interface in plain `.rs`, new fields while running | 100,000 moving entities in under 1 ms a tick. A field is added with no restart. A crashing script loses under a second. |
| 2 | **Live link 2.** The `aero` tool, paths, token test, player role, recording | An agent finishes the existing campaign as a player, through sight only, in `step` mode |
| 3 | **Renderer core.** Frame graph, culling, visibility buffer, materials, lights, shadows, upscaler, GLB and PNG import | The five scenes look as good as today and run faster on both GPUs |
| 4 | **Physics and animation** | 5,000 falling boxes stay stable at 60 ticks. A character runs, jumps, climbs stairs and becomes a ragdoll. |
| 5 | **Audio, UI, text, motion graphics, particles** | A full menu, HUD and a short cinematic made by an agent through the link |
| 6 | **Beauty.** Bounced light, reflections, fog, water, sky, terrain, foliage | The station scene at full quality inside the frame budget |
| 7 | **2D, 2.5D, navigation, streaming** | The three tiny games run |
| 8 | **Replace borrowed parts.** Own shader compiler, windowing, sound output, compression, hashing | Same results as the borrowed versions |
| 9 | **Kits and the first real game** | Decided with you when we get there |

Steps 3 and 4 can run at the same time once step 1 is done, because they only meet through the world.

## 12. Biggest risks

| Risk | What we do |
|---|---|
| **Too much at once.** This is a list that large teams spend years on. | Gates in order. Each step is useful alone. Nothing from a later step starts early. |
| Rattle breaks or stays Linux-only | The Rust build is kept working at all times |
| A bug in Rattle's compiler | The two builds play the same replays and must agree |
| Our own system is slower or worse than a known one | Benchmark against it, and keep the borrowed one until ours wins |
| GPU bugs that hang the machine | Vulkan's validation layers on in development, and new passes tested off screen first |
| Agents make a mess together | Claims, versions, undo and replays |

## Sources

- [Rattle repository](https://github.com/anthropics/rattle)
- [Vulkan descriptor heaps](https://docs.vulkan.org/guide/latest/descriptor_heap.html)
- [Two-pass occlusion culling](https://medium.com/@mil_kru/two-pass-occlusion-culling-4100edcad501)
- [id Software's global illumination talk, SIGGRAPH 2025](https://www.advances.realtimerendering.com/s2025/content/SOUSA_SIGGRAPH_2025_Final.pdf)
- [Box3D announcement](https://box2d.org/posts/2026/06/announcing-box3d/) and [SIMD in Box2D](https://box2d.org/posts/2024/08/simd-matters/)
- [Anthropic on code execution and tool cost](https://www.anthropic.com/engineering/code-execution-with-mcp)
- [OmniGameArena, on agents in real-time games](https://arxiv.org/pdf/2606.09826)
