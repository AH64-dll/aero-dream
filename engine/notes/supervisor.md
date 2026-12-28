# Script swaps and recovery

From engine/ with the internal checkout environment loaded, run
`bash scripts/check-scripts.sh`. This builds release shared objects in separate files,
disables core dumps in the test shell and runs intentional failures in child processes.
A nonzero exit means a correctness check failed. Inspect timing separately.

## Measurements

25 December 2026, Ryzen 5 8645HS, Linux, rustc release. Each distribution contains
500 consecutive ticks after warmup. Times include script dispatch and world.end_tick.
Each mover translates and integrates a quaternion. The guarded game adds Game::tick
and recovery snapshots. It has no renderer or physics systems.

| 100,000 entities | Median ms | p95 ms | Maximum ms |
|---|---:|---:|---:|
| Original script | 0.827 | 0.845 | 1.158 |
| Migrated script | 0.834 | 0.844 | 1.071 |
| Guarded game, original script | 0.837 | 2.190 | 2.343 |

The 1 ms gate remains open. A checkpoint copies the world into a reusable save buffer
and writes that buffer into a shared Linux memory file. These ticks dominate the tail.
Measure the guarded workload when changing how snapshots are made. The previous
benchmark reported the best tick and excluded recovery work.

The trial started in 0.34 ms. The original world ran another 73 ticks before approval.
The swap inserted gain between speed and turn in 5.145 ms. The checker compared every
mover's values and default, verified place data and tick continuity, measured actual
movement with both modules, then removed the field and checked the original rows.
Panic, timeout, non-finite output, invalid memory access and a non-module were refused
without changing the live world hash.

## Crash loops and endless loops

The game marks in the shared memory when its scripts begin and end a tick. If one tick's scripts take more than
10 s, the supervisor ends the game and recovers it like after a crash. Loading and drawing aren't measured.
Use `--no-guard` with a debugger.

A world that crashes the only code there is would crash again after each recovery. After three crashes in 30 s
the game comes back with `pace step`: time stands still, commands work, and the log says how to go on. It closes
after ten. The code that a game begins or recovers with doesn't count as a swap. Before, a second crash brought
the broken code back, and two modules could come back as one.

`python scripts/check-game.py` plays all of it in games/chase: 19 s.

## Recovery scope

The guard owns a Linux memfd inherited across fork. The game publishes a snapshot
before the first tick and then at intervals of 15 simulation ticks or 400 ms at tick
boundaries. The writer alternates between two slots of up to 256 MiB each. It changes
the active byte only after writing the payload and length. The supervisor reads after
the child exits. An interrupted write leaves the prior slot available. The existing
five-second disk backup is a fallback. A failed publication logs an error and can
leave an older recovery point. Speculative simulations do not publish trial worlds.

A module passed the 60-tick trial, then aborted in the real game at tick 137. The
supervisor loaded the previous module and recovered tick 135 with the expected entity
position. It ran through tick 160. The loss was two ticks, about 33 ms of simulated
time. This measures state loss, not restart latency. The supervisor does not maintain
a shared live world at every tick. Last-tick recovery, large snapshot failure handling
and Rattle parity still need work.
