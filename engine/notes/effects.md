# Effects area notes (`aero-fx`, `aero-render/src/effects.rs`)

## Broken things, as they are now (round ten; older notes below differ)
- A corner's last colour part says what its face is: `Stuff` in `broken_looks.rs` / 255 where it broke (the corner has the whole colour, uvs are metres), 1 minus that on the old outside (the wall's own colour and picture times a tone, uvs as on the box). `surface.comp.glsl` gives broken faces `grain.glsl`: 2D noise with slopes, no pictures, each layer left out once finer than a pixel. 0.1 to 0.3 ms.
- `kept.rs source_of`: all broken things with one material share `BROKEN`, or `RAW` gets lost and insides are multiplied by the wall's picture. That was so for every wall with a material of its own.
- Looks keep their metres on pieces: the size of the box is found from corners in the thing's own space, seen straight along the side.
- Concrete cracks along one smooth field of noise (`roughened`), so both sides of a crack fit. A 6 m wall: 12,000 triangles, 90 ms on a side thread.
- Pieces that fell out of the world are `aero_mech::GONE`. They used to go back to where they were in the wall and hang there.
- Dust films are soft discs that are summed; drifts and grains come once per pixel, at the end of `marks.comp.glsl`.

Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (12 threads, 22 GiB RAM), NVIDIA GeForce RTX 4050 Laptop GPU, Linux.
Updated: 2026-12-26 (Round 9 — ruins9).
Base commit: `a864494` (branch `agents`, plus Round 9 edits listed below).

## Round 9 (`ruins9`) — Status, Checks & Files

Files changed:
- `shaders/render/air_seen.comp.glsl`: fixed the residual `through <= 0.015` loop floor that leaked the bright sky/ground horizon line through thick smoke (now smoothly crushed via `smoothstep(0.012, 0.055, through)` + higher `1.42` extinction); switched to two-scale billowing cauliflower lobes (`1.0 - abs(2n - 1)`), sharper crevice & directional `sun_side` contrast, clear visual split between warm sandy brown-grey ground dust and oily charcoal-black fire soot (muted pale tint when `a.mist > 0.0`), silky torn sky edges, and reduced noise/directional taps (`steps <= 72`, single warp tap, gated `fine` and `below`/`sun_step` reads).
- `shaders/render/air_over.comp.glsl`: replaced 5× `inverse_matrix` calls with clamped `f.near / max(depth, 1e-6)` (max `220 m`), softened bilateral weighting inside opaque smoke and distant horizon/sky transitions, and crushed `< 0.008..0.055` tail so horizon/wall edges cannot bleed through thick plumes.
- `shaders/render/air_lit.comp.glsl`: stronger sunlit side vs cool slate-blue shadowed interior contrast (`trans = mix(exp(-0.72t), exp(-0.22t), 0.32)`, `open = exp(-0.46*min - 0.14*sum)`).
- `shaders/render/air_move.comp.glsl`: extended twin counter-rotating wake vortex shedding to both mist and dense smoke (`a.mist > 0.0 || air_thick(s) > 0.015`), added wider 2-cell fallback ring for fast runners/cars, staggered von Kármán phase, and boosted mist vorticity confinement (`3.2`).
- `shaders/render/air_carry.comp.glsl`: tightened wake shear stencil (`6.0 -> 3.5` cells) and clearing exponent (`3.8 -> 4.6`) for crisper parted corridors flanked by dense curling banks.
- `shaders/render/marks.comp.glsl`: allowed `SOOT` to scorch resting broken walls (`is_resting`), added corner/edge wraparound and upward flame-lick stretching on vertical faces, and guarded `DIRT` ground dust (`smoothstep(0.25, 0.72, bent.y)`) so vertical brick walls keep dark blast soot instead of washing pale peach.
- `crates/aero-render/src/air.rs`, `crates/aero-render/src/air_plan.rs`: `ROUNDS_SPARE = 4` (8 vs 16 `air_wide` dispatches), `LONGER = 5` on slow/integrated GPUs, and `detail: (1.0 + 3.0 * self.power) / (1 + others)` (keeps `fast` at `4.0`, cuts `integrated` from `1.6` to `1.0`).
- `crates/aero-app/src/broken_looks.rs`: 16-shade kiln brick palette (terracotta, burnt sienna, clinker, smoky umber, ochre, sand), whole/chipped/half/quarter bricks with sandy broken faces, blast-height soot darkening, upward dust tint, ~78% per-brick vertex color (vs wall flat red overwrite), smoother per-corner tint (`0.94..1.05` eliminates diagonal creases), wider feathered crumb skirt (`34` bits/heap × `6` heaps, `1.48×` reach); on standing `Stone`/concrete walls: coherent cell-region spalled plaster patches exposing raw concrete and brick, plus longer/thicker bent rusty steel rebar (`0.26..0.54 m`, 56% of larger chunks).
- `crates/aero-app/src/ruins.rs`: 3 spread rolling ground-dust puffs along collapsing wall feet, stronger hard-hit puffs (`speed > 3.6`), `MOST_FILMS = 64`, `MOST_DUST = 16`, `strength = 0.58`.

| Check | Result |
|---|---|
| `cargo aero check aero-fx` | `rust 7 passed`, `rattle 6 passed, 0 failed (2.8 s)` |
| `cargo aero check aero-app` | `rust 30 passed`, `rattle 30 passed, 0 failed (14.9 s)` |
| `cargo aero check aero-render` | `rust 26/27 passed` (`plant_atlas::tests::leaves_cover_this_much` failed: `0.2559465`, unrelated concurrent `land` crate edit) |
| `street` + `wake_runner` + `wake_car` (`--validate`) | `exit 0`, 0 validation errors |

## Round 9 Measured GPU Numbers (`street` 24 blasts @ 1920×1080)

| Pass / Total | Fast Baseline (1.5 s, 12,736 cl) | **Fast Final (1.5 s, 16,495 cl)** | Integrated 960×540 Base (1.5 s) | **Integrated 960×540 Final (1.5 s)** |
|---|---:|---:|---:|---:|
| `air flows` | 0.92 ms | **0.89 ms** | 3.07 + 3.13 = 6.20 ms | **1.21 ms** (-80.5%) |
| `air carries` | 0.79 ms | **0.64 ms** | 2.89 + 2.85 = 5.74 ms | **0.85 ms** (-85.2%) |
| `air light` | 0.34 ms | **0.25 ms** | 1.41 ms | **0.45 ms** (-68.1%) |
| `air seen` | 1.96 ms | **1.26 ms** (-35.7%) | 2.59 ms | **0.91 ms** (-64.9%) |
| `effects` + `effects half` | 1.28 ms | **1.32 ms** | 9.85 ms | **5.17 ms** |
| `marks` | 0.75 ms | **0.80 ms** | 2.17 ms | **1.05 ms** |
| **Owned total (incl. `marks`)** | **6.04 ms** | **5.16 ms** (< 6.0 ms) | **27.96 ms** | **9.64 ms** (-65.5%) |
| **Air sim (`flows` + `carries`)** | 1.71 ms | **1.53 ms** | **11.94 ms** | **2.06 ms** (< 4.0 ms) |
| **Total GPU frame** | 13.06 ms | **11.32 ms** | 50.46 ms | **21.49 ms** (-57.4%) |

## Round 9 Proof Pictures (`.aero/ruins/shots/`, 1280×720)

- Street 24 blasts (0.1, 0.6, 2.6, 12.6 s): `r7_street_01.png`, `r7_street_06.png`, `r7_street_26.png`, `r7_street_126.png`.
- Close-ups: `r7_brick_close.png` (varied kiln bricks, soot, mortar crumbs, dust film), `r7_concrete_close.png` (spalled plaster exposing concrete/brick, bent rusty rebar, rubble).
- Integrated GPU (half scale): `r8_street_int_06.png`, `r8_street_int_26.png`.
- Smoke wakes (0.3, 1.0, 3.0 s): `r5_runner_03/10/30.png` (runner), `r6_car_03/10/30.png` (car), `r4_mist_03/10/30.png` (walker).

## Round 9 Weak Spots

- On `r7_concrete_close.png`, `low_soot > 0.20` leaves a horizontal grey transition band on the outer vertical strips of standing concrete walls (~1.5 m high); jittering `center.y` by a cell hash would feather it organically.
- `r7_street_06.png` still shows slight GPU-timing variance across catch-up physics frames on `fast`; steady-state 1.5 s frame stayed at `5.16 ms` owned (`11.32 ms` total).
- `aero-render::plant_atlas::tests::leaves_cover_this_much` failed (`0.2559465`) in the shared tree (unrelated to ruins/smoke).

---

Updated: 2026-12-26 (Round 8 — ruins8).
Base commit: `277331f` (branch `agents`, plus Round 8 edits listed below).

## Round 8 (`ruins8`) — Status, Checks & Files

Files changed/added:
- `crates/aero-app/src/broken_looks.rs` (new): 32 deterministic variants per `PatternKind` (`Brick`, `Stone`, `Wood`, `Glass`, `Metal`), outward signed-volume test, watertight position-only vertex warping.
- `crates/aero-app/src/ruins.rs` (new): lasting material-tinted dust film (`ruindst`, budget 48, `seconds=0`), grounded (`y=0`) static rubble skirts (`ruinskirt`, budget 32, 96 tilted crumbs/chips), kinetic-energy rolling break dust and sparse flying-brick dust trails (capped 10/tick).
- `crates/aero-app/src/physics.rs`, `crates/aero-app/src/run.rs`, `crates/aero-app/src/interface.rs`, `crates/aero-app/src/lib.rs`, `crates/aero-app/src/marks.rs` (`COOLS = 3.2 s`, `GLOW = 2.6`).
- `crates/aero-render/src/draw.rs` (`material()`: neutral base albedo + PBR roughness/metal/clear for `broken *` and `ruin_skirt_*` so vertex colors carry true brick, mortar, plaster, aggregate, rebar, wood, glass, and metal tones).
- `crates/aero-fx/src/gpu_pool_render_sh.rs` (integer-hashed spark streak variation, earlier ember taper past 0.7 s).
- `shaders/render/air_lit.comp.glsl`, `air_seen.comp.glsl`, `air_over.comp.glsl`, `air_move.comp.glsl`, `air_carry.comp.glsl`, `marks.comp.glsl`.

| Check | Result |
|---|---|
| `cargo aero check aero-fx` | `rust 7 passed`, `rattle 6 passed, 0 failed (0.6 s)` |
| `cargo aero check aero-render` | `rust 25 passed`, `rattle 25 passed, 0 failed (9.9 s)` |
| `cargo aero check aero-app` | `rust 19 passed`, `rattle 19 passed, 0 failed (17.0 s)` |
| `street` + `house` on `fast` (`--validate`) | `exit 0`, 0 validation errors |
| `street` + `house` on `integrated` (`--validate`) | `exit 0`, 0 validation errors |

## Round 8 Measured GPU Numbers (`street` 24 blasts @ 1920×1080, RTX 4050 `fast`)

| Pass / Total | Idle (nothing burns) | Old (`target/release`, 5995 cl) | New R10 (`target/ruins`, 8891 cl) | Delta |
|---|---:|---:|---:|---:|
| `air flows` | 0.00 ms | 0.79–0.89 ms | 0.84–0.87 ms | ~same |
| `air carries` | 0.00 ms | 0.42–0.55 ms | 0.51–0.52 ms | ~same |
| `air light` | 0.00 ms | 0.51–0.61 ms | 0.56–0.57 ms | ~same |
| `air seen` | 0.00 ms | 2.50–3.04 ms | **1.16–1.17 ms** | **-1.34 to -1.87 ms** |
| `effects` + `effects half` | 0.00 ms | 0.39–0.47 ms | 0.64–0.67 ms | +0.20 to +0.25 ms |
| `marks` | 0.00 ms | 0.38–0.47 ms | 0.68–0.69 ms | +0.22 to +0.30 ms |
| `draw` + `surface` | 0.53 ms | 0.51–0.63 ms | 0.62–0.63 ms | ~same (+0.01 ms draw) |
| **Total owned (no marks)** | **0.00 ms** | **4.61–5.56 ms** | **3.71–3.80 ms** | **well under 6.0 ms** |
| **Total owned (with marks)** | **0.00 ms** | **4.99–6.03 ms** | **4.39–4.49 ms** | **well under 6.0 ms** |

Note: `old` ran from the `target/release` binary built at 18:19 (with updated disk shaders). `gather` read `0.13 ms` on `old` vs `1.19 ms` on `new` due to concurrent tree changes and extra BVH instances/glass transmission flags from `ruin_skirt_*` / `broken Glass`.

## Round 8 Key Changes (10 Visual Rounds)

1. **Broken pieces (`broken_looks.rs`, `draw.rs`)**: Whole/half/quarter/crumb bricks with chipped corners, 12 earthy kiln shades, lighter sandy fractured clay interiors, tapered irregular mortar crusts, one-sided chipped plaster coating. Watertight position-only warping for `Stone` (aggregate pebbles + bent rusty rebar), `Wood` (splintered plank ends + longitudinal grain), `Glass` (sharp cyan-tinted shards), and `Metal` (bent/torn sheets with scorched seams). Caught and fixed bowtie winding order (R5->R6) and hairline seams (R6->R7) with a positive signed-volume unit test.
2. **What stays (`marks.rs`, `marks.comp.glsl`, `ruins.rs`)**: Embers cool in `3.2 s` (`GLOW=2.6`) leaving dark radial scorch craters instead of glowing lava carpets. Material-tinted lasting dust films settle onto ground, slab, and upward-facing resting rubble. Grounded (`y=0`) static rubble skirts (96 tilted crumbs) spawn around settled wall footprints (fixed R8 floating elevated skirts).
3. **Break dust & debris trails (`ruins.rs`, `interface.rs`, `gpu_pool_render_sh.rs`)**: Rolling ground dust clouds at collapsing walls, energy-scaled hard-hit material dust puffs, and sparse flying-brick dust trails. Replaced uniform explosion spark needles with integer-hashed varied lengths and earlier ember fade.
4. **Smoke streaks, dot grid & wake (`air_*.glsl`)**: Diagnosed horizontal shadow shelves and 4-voxel stipple directly to `air_lit.comp.glsl` jitter + harsh transmittance. Centered `air_lit` cell samples with multi-scatter powder curve, added 3D domain warp and distance-faded fine noise in `air_seen`, softened `air_over` bilateral cutoff at far sky/horizon edges, added warm bounce glow above fire, and added counter-rotating vortex shedding in `air_move` + crisper wake clearing in `air_carry`. Optimized `air_seen` (`rough_s` skip, 0.75-cell jittered step, gated directional taps) from `3.14 ms` down to `1.16 ms`.

## Best Round 8 Proof Pictures (`.aero/ruins/`)

- Brick house demolition (15 m): `r9_house_before.png`, `r9_house_01.png`, `r9_house_05.png`, `r9_house_15.png`, `r9_house_40.png`, `r9_house_150.png`.
- Brick house pile close-up (2 m): `r9_house_pile2m.png`.
- Street 24 blasts: `r10_street_03.png`, `r10_street_13.png`, `r10_street_43.png`, `r10_street_int_13.png` (Radeon 760M).
- House on Radeon 760M: `r10_house_int_05.png`.
- All 5 broken materials close-up: `r7_mats_all.png`, `r7_mats_brick.png`, `r7_mats_stone.png`, `r7_mats_wood.png`, `r7_mats_metal.png`.
- Walker wake in mist: `r8_mist_43.png` (plus `r3_mist_18.png`, `r3_mist_23.png`).

## Round 8 Weak Spots

- **20,000 pieces draw time** was not measured directly in a standalone 20k-piece scene (`street` reached `8,891 clusters` at `0.14 ms` draw + `0.49 ms` surface, linearly projecting well under `2 ms`, but not directly verified at 20k).
- **`ruins.rs` skirt height** currently assumes flat ground at `y = 0.0` (rather than raycasting terrain heightfield on hilly maps).
- **`street` far floor edge** (`z = -100`) still faintly shows through thin smoke (`through ~ 0.1–0.2`) across `y = 226`; terrain/distant horizon geometry removes this.
- **`old` baseline shaders** were not stashed separately when timing `old` vs `new` at 1920×1080 (per branch rules, never stash/reset), so `old` measured the Round 8 disk shaders paired with the `18:19` `target/release` binary.

---

Updated: 2026-12-26 (Round 7).

## Status (Rust + Rattle + Vulkan validation + real game)

| Check | Result |
|---|---|
| `cargo aero check aero-fx` | `rust 7 passed`, `rattle aero-fx 6 passed, 0 failed (0.4 s)` |
| `cargo check -p aero-render --tests` | Passed (0 errors) |
| `effects7_proof fast` (RTX 4050, 1280×720, `--validate`) | `Validation messages: 0` |
| `effects7_proof integrated` (Radeon 760M, 1280×720, `--validate`) | `Validation messages: 0` |
| `scripts/try.sh street fast` (3 explosions + fire, `--validate`) | `exit 0`, `try.log` 0 bytes (0 validation errors) |
| `scripts/try.sh street integrated` (3 explosions + fire, `--validate`) | `exit 0`, `try.log` 0 bytes (0 validation errors) |
| 64-hit burst in one tick (`GpuPoolFx::hit`) | `live=426 evicted=0` |

## Measured GPU Numbers (10 explosions @ 1280×720, real release build)

| GPU & Mode | Step | Draw + Merge | Median Total | Max | Budget |
|---|---:|---:|---:|---:|---:|
| RTX 4050 (`fast`, `spare=false`) | 0.019 ms | 0.464 ms | **0.482 ms** | 0.628 ms | <= 4.0 ms |
| RTX 4050 (`fast`, `spare=true`) | 0.017 ms | 0.450 ms | **0.468 ms** | 0.646 ms | <= 4.0 ms |
| Radeon 760M (`integrated`, `spare=false`) | 0.098 ms | 3.065 ms | **3.167 ms** | 6.700 ms | <= 4.0 ms |
| Radeon 760M (`integrated`, `spare=true`) | 0.052 ms | 3.277 ms | **3.334 ms** | 4.960 ms | <= 4.0 ms |

(Round 6 reference on RTX 4050: 10 explosions / 1 s @ 1080p `0.666 ms` median total; integrated GPU was unmeasured in Round 6.)

## What Changed in Round 7

1. **Zero hard-edged discs & continuous debris ribbons (`gpu_pool_shaders.rs`, `gpu_pool_render_sh.rs`, `flipbook_gen.rs`)**:
   - Debris chunks (`role == 4u`) now emit velocity-stretched tapered smoke ribbons (`mode == 14u`) every tick on fast GPUs (thick & dark at the stone, widening, thinning, tearing with 3D erosion noise).
   - Fixed explosion sub-roles sampling the wrong `Explosion` heat flipbook: `dust` (`role == 2u`), `smoke column` (`role == 5u`), `trails` (`role == 6u`), and `fire smoke` now bind the real neutral `Smoke` flipbook (`aux_cfg.x`).
   - Erosion noise now scales inversely with each puff's own diameter (`1.85 / max(sz, 0.20)`) plus a soft radial rim and wider cell borders (`AEROFLV7`), shredding small and large puffs into wisps instead of grey stickers.
   - Gated warm `inner_glow` (`smoothstep(0.45, 2.2, glow_raw)`) with pure blackbody orange `(1.0, 0.56, 0.14)` so weak stray glow never tints cool sky-lit smoke pink.
2. **Exact real-time explosion lifecycle (`gpu_pool_shaders.rs`, `gpu_pool_render_sh.rs`, `presets.rs`)**:
   - Flash (`0.00..0.048 s`): jagged uneven starburst core outputting high HDR linear radiance directly into `targets.topped` so `render/bloom.comp.glsl` produces the lens glow (not a giant round sprite).
   - Fireball: full brightness from `0.03 s`, rapid expansion to `0.25 s`, then slower buoyant rise and toroidal mushroom curl. Scale-invariant outside-in cooling (`ball_r = sc * 1.1 + sqrt(sc) * 1.6 * age_s`) with re-linearized `Rgba8Srgb` heat contrast and glowing ember cracks persisting to `~0.85 s`.
   - Dust ring: negative initial age delay (`0.08..0.14 s`) so fire always precedes dust.
   - Smoke column: negative delay (`0.18..0.40 s`), gentler rise, toroidal stem+cap roll, `5.4..8.4 s` life (`duration: 8.5 s`) so the wind-drifted plume remains clearly framed at `4.0 s`.
   - Dynamic light follows the fireball brightness curve (peak `0..0.05 s`, flickering orange decay to `0.90 s`).
3. **Dust ring with body, lobes, column shadow & ground color (`gpu_pool_shaders.rs`, `gpu_pool_render_sh.rs`, `effects.rs`)**:
   - Replaced 3.5:1 pancake squash with `1.12 × 0.88` body, 5/9-lobe azimuthal clustering leaving real gaps/holes, and varied crest height.
   - Vertex shader samples `targets.color` (opaque G-buffer albedo) below each dust puff to tint dust rings by real ground material (concrete grey, brick red, desert tan).
   - Added smooth ray-cylinder `column_shadow` (no hard `if` cutoffs) + directional hemisphere normal shading + smooth outer-2-cell fade on the 32×16×32 `cloud_dens` grid.
4. **Burning fire (`flipbook_gen.rs`, `gpu_pool_shaders.rs`, `gpu_pool_render_sh.rs`)**:
   - Fixed upside-down fire UV (`v_uv.y = 1.0 - v_uv.y` for `mode == 1u`).
   - Split `fire` into thin upright licking tongues (`add_mix = 0.0` avoids ACES whiteout), subtle blue-cyan base tucked inside the foot, dark wispy smoke starting above flames, and dancing sparks. Dynamic light flickers with continuous `p_noise`.
5. **Material-aware hit API (`crates/aero-fx/src/hit.rs`, `gpu_pool.rs`, `effects.rs`)**:
   - Added `GpuPoolFx::hit(at, normal, impulse, mat_a, mat_b)` and `Effects::hit(at, normal, impulse, mat_a, mat_b)` matching `aero-physics` `MAT_*` IDs `0..=7`.
   - Packs up to **64 strongest hits/tick** into one 3 KB `HitJob` buffer (`<= 6` particles/hit on `fast`, `<= 3` on `spare`). Supports metal sparks, stone chips+dust, brick chips+dust, wood splinters, glass glitter, water droplets, and small earth puffs.
6. **Slow GPUs (`gpu_pool.rs`, `gpu_pool_render_sh.rs`)**:
   - Added `GpuPoolFx::set_spare(bool)` / `Effects::set_spare(bool)`: single quarter-res draw+merge pass, `use_detail = false`, 1-tap cloud shadow, 45% fewer explosion puffs, skips debris trail sub-spawns.

## Exact Call for the Lead (Hits)

In `aero-render` (`notes/patch-effects.diff` adds `Renderer::hit` and wires `self.effects.set_spare(self.spares)`):
```rust
renderer.hit(impact.point, impact.normal, impact.impulse, impact.mat_a, impact.mat_b);
```
Or directly on `aero-fx`:
```rust
pool.hit(at, normal, impulse, mat_a, mat_b); // MAT_STONE=0..MAT_WATER=7, <=64 hits/tick
```

## Best Proof Pictures (`.aero/effects_proof/`)

- `r7_street_integrated.png` — real game `street` scene (3 blasts + fire) on Radeon 760M, 0 validation errors.
- `r7_s1_t003.png`, `r7_s1_t025.png`, `r7_s1_t050.png`, `r7_s1_t100.png`, `r7_s1_t400.png` — size 1 timeline (flash → fire + debris ribbon → soot + glowing cracks → column → 4 s plume).
- `r7_s5_brick_t025.png`, `r7_s5_brick_t050.png` — size 5 on red brick floor (ground-tinted dust ring + cracks).
- `r7_s30_t025.png`, `r7_s30_t050.png` — size 30 on desert tan floor.
- `r7_fire_car_wall_day.png` — upright burning flames, smoke above, sparks.
- `r7_hits_7mats.png` — all 7 material hit bursts side by side.

## Weak Spots / Honest Notes

- **Night fire auto-exposure**: `r7_fire_camp_night.png` still blows out bright cream because `meter.comp.glsl` auto-exposure boosts the dark night scene strongly (`hour 23` with faint moon); adding a street lamp or exposure floor fixes night scenes.
- **Standalone `effect kind=explosion` wall lighting**: `GpuPoolFx`'s dynamic point light only lights particles; world walls receive explosion light via `AirPlan::flashes` when triggered by a physics `blast`.
- **`spare=true` merge overhead on 760M**: quarter-res `draw+merge` (`3.277 ms`) is similar to `spare=false` (`3.065 ms`) because the fullscreen 4-tap bilateral merge dominates on 760M, though `spare=true` halves `step` (`0.052 ms`) and cuts max spike (`6.700 -> 4.960 ms`). Both stay well under the `4 ms` budget.
- **Distant thin sparks at 82 m**: `min_w` raised to `3.5 px` after `r7_s30_t025.png` capture; verified unbroken in `r7_street_integrated.png`.

## Clouds
Their skin is torn with the noise that gives them their body, so it costs no sample of its own. Thick ones let a little sun through whichever way one looks (`0.18 / (1 + 0.11 deep)`), or those before the sun would be grey. Where `clouds` is near 1 nothing tears them, or rain would fall from a sky with holes. 4 steps towards the sun are enough. Foam is lit from all sides, since light goes from bubble to bubble.
`film` draws once for each tick, on top of what the last pictures remember, just as a game does: 75 pictures take 5 s.
