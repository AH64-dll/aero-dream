#!/usr/bin/env bash
# stumble.sh FOLDER fast|integrated "COMMANDS"
# What one live change costs a game that runs at real speed: the longest turn of the main loop, and what it was busy with.
# Over 16 ms is a stumble that players see. It works on a copy of the game.
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${CARGO_TARGET_DIR:-$root/target}/release
copy=$(mktemp -d); trap 'rm -rf "${copy:?}"' EXIT
cp -r "$1/." "$copy"; rm -rf "$copy/.aero"; mkdir "$copy/.aero"; log=$copy/.aero/run.log
[ -f "$copy/code/lib.rs" ] && { "$bin/aero" do "$copy" -- code || exit 1; }
timeout 100 "${RUN:-$bin/aero-run}" "$copy" --hidden --gpu "$2" --size 1280x720 >"$log" 2>&1 &
for _ in {1..150}; do [ -S "$copy/.aero/live" ] && break; sleep .1; done
say() { "$bin/aero" live "$copy" stumble "$1" -- "$2"; }
say builder "step 60t; pace real" >/dev/null
say player "play wait 7s" >/dev/null & plays=$!
sleep 1.5; say builder "$3" | head -8; sleep 4
say builder perf | grep "worst turn"
wait $plays; say builder quit >/dev/null; wait
grep -iE "panick|ERROR" "$log" | head -5
true
