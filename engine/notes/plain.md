# The plain way: pictures without a graphics card

Date: 2026-12-30. Machine: 4 cores of a server in the cloud, no graphics card, Vulkan by Mesa's llvmpipe.
`graphics.level=5`, or 0 where the processor is the only device. A scene without `graphics` keeps the full look.

## How it goes

The processor paints by itself, eight pixels at a time and on all cores. The driver only copies the picture and draws the
interface on top.

| Step | File |
|---|---|
| Which things are seen, in which of up to 5 versions (0.7 pixels wrong at most), with the 4 nearest lamps | `plain_work.rs`, `plain_mesh.rs` |
| Vertices are turned, triangles cut and sorted into tiles of 64 pixels | `plain_turn.rs`, `paint_setup.rs` |
| Two maps of shadows: what is still stays from picture to picture, what moves is drawn anew | `paint_shade.rs` |
| Each tile: depth and owner of each pixel, then light in rows, sky, lines, what one sees through, particles, bytes | `paint_fill.rs`, `paint_row.rs`, `paint_light.rs`, `paint_puffs.rs` |
| Edges are smoothed from where the triangles' borders really go through a pixel | `paint_smooth.rs` |
| Marks lie on what is below them, from a sheet of baked kinds | `paint_marks.rs` |

`look.line`, `look.bands`, glow, fog, warmth, contrast and exposure mean the same as on a card.

## What it costs

`aero benchmark games/plainstreet --size=640x360`: 16,000 triangles seen, 11,000 in shadows, 24 toys of 15 shells, ten
effects, 60 marks. Milliseconds, medians.

| | picture | paint | triangles | shadows | particles | rest |
|---|---|---|---|---|---|---|
| games/reality before, light level | 549 | | | | | |
| first painter | 27 | 15.7 | | | | |
| best of several runs, before the insides of triangles were skipped | 26.1 | 15.1 | 4.6 | | | |
| best of several runs, after | 20.5 | 11.5 | 3.5 | | | |

Four other programs were at work on the same cores while the last two rows were measured, in turns. Single runs were between
20 and 70 ms, so read them as what is possible and not as what always comes out. The aim of 18 ms isn't reached for sure.
**Measure again on a quiet machine.** The first row is another scene.

Where a picture's time goes (`scripts/prof.py`): tiles 52% (light 12, numbers of rows 10, particles 9, see-through 6, bytes 6,
edges 5), turning and sorting triangles 18%, the rest is shadows, sky and the tick.

## Pacing

A window aims for 30 pictures a second here (`graphics.rate` sets another number) and paints fewer pixels when that isn't
reached, down to 0.45 of the width; `graphics.scale` is the most. At most four ticks are caught up for one picture, and time
goes slower where ticks take longer than they last. The processor has painted a picture before it hands it on. How long an input takes to the screen wasn't measured.

## Levels for other devices

| Level | Rays | Shadows | Corners | Smear | For |
|---|---|---|---|---|---|
| 5 plain | no | 2 maps | no | no | no card; anybody may choose it |
| 1 light | no | simple maps | yes | no | integrated cards. 0 takes it there |
| 2 medium | half, if the card can | soft, without rays | yes | no | large cards without rays: 0 takes it there |
| 3 full | all | rays | yes | yes | large cards with rays: 0 takes it there |

Level 2 traces rays on an integrated card that can, which is slow in 1920x1080: `rate` then takes pixels away. Read in the code
only: there was no such card here, so **levels 1 to 3 are not measured on real cards**.

## Not done

- Things hidden behind houses are still turned and sorted: a coarse depth would save a part of `triangles`, not measured how much.
- Pictures and ticks take turns. Side by side, both could last longer.
