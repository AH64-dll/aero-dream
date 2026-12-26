# Effects area notes (`aero-fx`, `aero-render/src/effects.rs`, `aero-app/src/interface.rs`)

Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (12 threads, 22 GiB RAM), NVIDIA GeForce RTX 4050 Laptop GPU, Linux.
Updated: 2026-12-26 (Round 6).

## Status (Rust + Rattle + Vulkan validation)

| Check | Result |
|---|---|
| `cargo aero check aero-fx` | `rust 5 passed`, `rattle aero-fx 4 passed, 0 failed (0.4 s)` |
| `cargo check -p aero-render --tests` | Passed cleanly |
| `aero-render` proof suite (9 frames, 1280×720, `--validate`) | `Validation messages: 0` |
| `aero-run` full binary build | Blocked outside our area by WIP `HumanoidGait` fields in `crates/aero-app/src/animation.rs:255` |

## Measured GPU Numbers (RTX 4050 Laptop GPU, release, final build)

| Benchmark | Round 5 (before) | Round 6 (after) | Budget |
|---|---:|---:|---:|
| 200 emitters / 200k particles (full-res draw) | 4.321 ms | **0.707 ms** (`total 0.843 ms`) | — |
| 200 emitters / 200k particles (half-res + merge) | 2.243 ms | **0.727 ms** (`total 0.864 ms`) | **<= 1.2 ms** |
| 1M particles `step+sort` median | 0.616 ms | **0.596 ms** (`min 0.594, max 0.630`) | — |
| 10 explosions / 1 s, camera inside smoke @ 1080p | unmeasured | **0.648 ms** draw, **0.666 ms** median total (`max 1.013 ms`) | **<= 3.0 ms** |

## Integrated GPU (Radeon 760M) Guidance

Not directly benchmarked (validation + desktop safety). For `Prefer::Integrated`: render all volumetric smoke/dust/explosion puffs into the quarter-res target (`lod_mode = 2` unconditionally), disable the 6-way/motion-vector detail branch (`use_detail = false`), and cap pool capacity at 50k–100k particles (keeps 10 explosions inside smoke well under ~4–5 ms on 760M memory bandwidth).

## What Changed in Round 6

1. **Ground steps & soft depth (`gpu_pool_render_sh.rs`, `gpu_pool_shaders.rs`, `effects.rs`)**:
   - Soft depth fade now scales by each puff's **actual world diameter** (`0.68 * sz` for clouds, `0.32 * sz` for others) using exact depth texel center UV.
   - `pool_merge_frag_glsl` now linearizes reversed-Z depth (`near_plane / max(d, 1e-6)`) for relative bilateral weighting (`exp(-abs(z_h - z_full) / max(z_full * 0.14, 0.22))`), removing rectangular floor stairs while preserving sharp foreground silhouettes.
   - Ground-contact puffs squash/flatten gently and roll tangentially outward along the floor instead of bouncing vertically or cutting in half.
   - Rain streaks thinned (`size 0.032..0.052`, softer translucency); ground splash morph tightened (`max_t = 0.28 m`) to eliminate mid-air blue bubble splashes.
2. **One cohesive cloud (`flipbook_gen.rs`, `gpu_pool_types.rs`, `gpu_pool_shaders.rs`, `gpu_pool_render_sh.rs`)**:
   - Fixed inverted dark-center / bright-rim 6-way transmittance in `flipbook_gen.rs` by starting rays on the front hemisphere with a multi-scattering floor and gentle directional slope; bumped cache magic to `AEROFLV6`.
   - Added a seamless 32³ R8 3D noise texture for **scale-adaptive 2-frequency world-space erosion**, dissolving circular puff rims identically at 1 m and 30 m.
   - Added a **shared 32×16×32 cloud density & glow grid** (128 KB total, cleared via `cmd.fill`, splatted atomically in `pool_sim_glsl`, sampled with **trilinear interpolation** in `pool_render_frag_glsl`), giving unified sun self-shadowing (matching `air_lit.comp.glsl`), sky occlusion, and warm internal fireball glow.
3. **7-layer explosion lifecycle & `blast` dedup (`gpu_pool_types.rs`, `gpu_pool_shaders.rs`, `gpu_pool_render_sh.rs`, `presets.rs`, `effects.rs`)**:
   - One `effect name=explosion size=S` expands into 7 roles: flash + dynamic light (`role 0`), dense boiling fireball dome (`role 1`), ground shock dust skirt (`role 2`), velocity-stretched sparks (`role 3`), angular dark tumbling debris (`role 4`) spawning wispy smoke trails (`role 6`), delayed rising smoke column drifting with `sky.wind` (`role 5`), and floating embers (`role 7`).
   - Verified scale invariance at **1 m** and **30 m** (debris bounded via `sqrt(S)` clamp; cloud grid centered ahead of camera and scaled gently by height).
   - Fixed `Effects::step` advancing paused/repeated `Picture::take` frames (`any_new` guard).
   - Added `blast` dedup in `effects.rs`: skips `effect name=explosion` when `AirPlan::booms` already owns a blast within `1.5 * fireball(power)` and `1.2 s`.
4. **Cost & two-tier resolution (`gpu_pool.rs`, `gpu_pool_render_sh.rs`)**:
   - Split rendering into **quarter-res** (`lod_mode = 2`) for near/large low-frequency clouds and **half-res** (`lod_mode = 1`) for crisp/medium/far particles.
   - Added vertex-stage sub-pixel culling, near-camera fade/size cap, adaptive overdraw decimation deep inside dense clouds (`ld > 8.5` keep 1/2 larger, `ld > 18` keep 1/4 larger), and fast 1-fetch fragment path when `view_z >= 20 m`, `rad_px < 24`, or quarter-res.
5. **Simulated smoke match & wakes (`presets.rs`, `gpu_pool_render_sh.rs`, `effects.rs`)**:
   - Aligned particle smoke `(0.55, 0.55, 0.55)`, dust `(0.46, 0.40, 0.33)`, soot `(0.035, 0.030, 0.028)`, and dual-lobe Henyey-Greenstein phase (`mix(hg(-0.2), hg(0.65), 0.6)`) with `shaders/render/air_seen.comp.glsl`.
   - Collected up to 32 moving bodies from `AirPlan::moments` and `scene.moving()` and uploaded `FxBody` to `pool_sim_glsl` for bow-wave push, slipstream drag, and swirling wake vortices.
6. **`play press NAME`**:
   - Already implemented and tested in `crates/aero-live/src/play.rs` (`Act::Press`, `Pilot::presses`), `crates/aero-game/src/game.rs` (`System::press`), `crates/aero-game/src/tests.rs::recordings_know_what_was_pressed_in_menus`, and `crates/aero-app/src/interface.rs::Interface::press`.

## Visual Iterations Summary

1. **It. 1 (`fx_day.png`)**: Caught sharp 2 m grid blocks in cloud shading → switched `p_cloud_read` to 8-tap trilinear interpolation.
2. **It. 2 (`aero-render` real pipeline)**: Caught `Picture::take` warmup skipping past early explosion frames, diamond flash edge, pale ACES-bleached fire, giant oval debris at 30 m, hollow orange debris rings, and off-center cloud grid at 75 m.
3. **It. 3**: Fixed all 6 (added `any_new` guard, strict radial flash fade, saturated ACES blackbody ramp, dense fireball dome, delayed smoke column fade-in, angular dark shrapnel, forward-centered height-scaled cloud grid).
4. **It. 4 (`closer.py`)**: Verified zero rectangular floor stairs and smooth chimney cauliflower lobes; caught faint dotted diagonal sparks at 75 m and polka-dot debris trails → added min spark screen width and softer larger trail wisps.
5. **It. 5 (`closer.py`)**: Widened spark Gaussian core (`16.0 -> 5.5`) so foreground/mid-ground streaks at 30 m render unbroken.

## Proof Images (`.aero/effects_proof/`)

- `r6_boom1_t02.png`, `r6_boom1_t12.png`, `r6_boom1_t30.png`, `r6_boom1_t65.png`, `r6_boom1_t120.png` — 1 m explosion lifecycle from flash to wind-drifted plume.
- `r6_boom30_t24.png` — 30 m explosion seen from 75 m away.
- `r6_chimney_air_wake.png` — particle chimney smoke (left), simulated `air` smoke (right), orange capsule carving wake through floor smoke (center).
- `r6_rain_ground.png` — soft fire, rain streaks, and ground-contact smoke without rectangular stairs.
- `r6_blast_dedup.png` — `blast` + `effect name=explosion` at same spot renders only one explosion.

## Weak Spots / Not Done

- **Direct GPU 3D `AirBox` flow sampling**: particles read moving bodies from `AirPlan::moments` and `scene.moving()`, but do not yet sample the GPU 3D `flow` velocity texture directly inside `pool_sim_glsl` (minimal optional patch in `notes/patch-effects.diff`).
- **Distant thin diagonal sparks**: at 75 m against bright sky, ultra-faint diagonal sparks still show mild 4× zoomed half-res pixel stepping.
- **Full `aero-run` / `scripts/try.sh` check**: blocked by WIP error in `crates/aero-app/src/animation.rs:255` (another helper's file). Verified through the full `aero-render` pipeline (`Renderer::draw`, ACES tonemapper, shadows, sky, `air`, `--validate`, 0 messages).

## Skill line for `.claude/skills/aero-game/SKILL.md` (<= 40 words)

`effect kind=fire|smoke|sparks|explosion|dust|rain|snow|magic|splash|portal|leaves size=S amount=A on=1` — GPU particles share world noise, sun cloud shadows, `sky.wind`, and moving-body wakes. `explosion` includes flash, fireball, shock ring, sparks, debris trails, smoke column, and embers; `blast` dedupes automatically.
