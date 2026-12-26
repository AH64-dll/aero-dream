# Effects area notes (`aero-fx`, `aero-render/src/effects.rs`)

Machine: AMD Ryzen 5 8645HS w/ Radeon 760M Graphics (12 threads, 22 GiB RAM), NVIDIA GeForce RTX 4050 Laptop GPU, Linux.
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
