#!/usr/bin/env bash
# check-together.sh fast|integrated|software: two programs play one game. Houses blow up while both players walk, and
# both must have the same game all the time. RUN= and RUN2= take other programs for the host and the guest.
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd); cd "$root"
bin=${CARGO_TARGET_DIR:-$root/target}/release gpu=$1
out=$(mktemp -d "${TMPDIR:-/tmp}/aero-together.XXXX"); port=$((20000 + RANDOM % 20000))
cp -r fixtures/scenes/street "$out/host"; rm -rf "$out/host/.aero"
cat >>"$out/host/start.aero" <<'S'
add hero place position=0,1,6 walker controls mover guests model shape=box material color=0.9,0.4,0.1
add eye place parent=hero position=0,0.7,0 camera rank=5
add crate place position=2,3,2 model shape=box body
S
cp -r "$out/host" "$out/guest"
start() { # FOLDER PROGRAM ARGUMENTS..
    local game=$1 run=$2; shift 2; mkdir -p "$game/.aero"
    timeout 120 "$run" "$game" --hidden --no-guard --validate --size 640x360 --gpu $gpu "$@" >"$game/.aero/try.log" 2>&1 &
    for _ in {1..150}; do [ -S "$game/.aero/live" ] && return; sleep .1; done
    echo "FAILED: $game didn't start"
}
say() { local game=$1; shift; "$bin/aero" live "$out/$game" try "$1" -- "$2" 2>&1 | sed "s/^/$game: /"; }
start "$out/host" "${RUN:-$bin/aero-run}" --host $port
start "$out/guest" "${RUN2:-${RUN:-$bin/aero-run}}" --join 127.0.0.1:$port
for _ in {1..100}; do say guest builder "get hero-p1.controls.player" | grep -q " 1" && break; sleep .1; done
{
say guest builder "players
get hero-p1.controls.player"
boom=$(for i in {0..11}; do echo "set b${i}_a.blast.go=1"; done)
say host builder "$boom"
say guest player "play forward 1s, look left 40, forward+sprint 1s, jump, wait 1s" & other=$!
say host player "play right 1s, forward 1s, wait 1s"; wait $other
say host builder "set crate.place.position=0,5,0"
say guest player "play back 2s
shot 640 names"
sleep 2
say host builder "players
ls hero-p1
shot 640 names
log 30"
say guest builder "players
get hero-p1.place.position
set crate.place.position=0,1,0"
say guest builder "leave
players"
sleep 1
say host builder "find hero
log 5
perf"
say guest builder quit; say host builder quit
} | tee "$out/said"
wait
cat "$out"/*/.aero/try.log
code=0
grep -q "had another game" "$out/said" && { echo "FAILED: the games weren't the same"; code=1; }
grep -q "the same game at tick [1-9]" "$out/said" || { echo "FAILED: nothing was compared"; code=1; }
grep -q "guest: ERROR nobody can" "$out/said" && { echo "FAILED: the guest got no figure"; code=1; }
grep -qE "VUID|panicked" "$out"/*/.aero/try.log && code=1
echo "in $out"; exit $code
