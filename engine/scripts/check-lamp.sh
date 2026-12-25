#!/usr/bin/env bash
# From engine/, after building aero and aero-run in release mode.
set -euo pipefail
bin=${CARGO_TARGET_DIR:-target}/release
dir=$(mktemp -d)
echo "Scratch captures and validation log in $dir"
cp fixtures/lamp/* "$dir/"
"$bin/aero-run" "$dir" --hidden --no-guard --validate --gpu "${1:-fast}" >"$dir/log" 2>&1 &
pid=$!
cleanup() {
    if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || true; fi
    cat "$dir/log"
}
trap cleanup EXIT
for i in {1..200}; do
    test -S "$dir/.aero/live" && break
    kill -0 "$pid"
    sleep .05
done
live() { timeout 20 "$bin/aero" live "$dir" test "$1" -- "$2"; }
live player 'play jump' | grep 'lamp ahead'
live player 'shot 640'
live builder 'set wall.model.material=glass'
live player 'shot 640'
test -s "$dir/.aero/shot-1.png"
test -s "$dir/.aero/shot-2.png"
if cmp -s "$dir/.aero/shot-1.png" "$dir/.aero/shot-2.png"; then exit 1; fi
live builder 'set lamp.model.shape=missing.glb'
if live player 'shot 640' >"$dir/error" 2>&1; then exit 1; fi
grep 'missing.glb' "$dir/error"
live player 'play jump'
(live builder 'log' 2>&1 || true) | grep 'ERROR loading asset: missing.glb'
live builder 'set lamp.model.shape=signal-lamp.glb'
live player 'play jump' | grep 'lamp ahead'
live builder 'set wall.model.material=tiles'
live builder 'set tiles.material.image=signal-lamp.glb'
if live player 'shot 640' >"$dir/error" 2>&1; then exit 1; fi
grep 'signal-lamp.glb' "$dir/error"
live builder 'set tiles.material.image=garden-stack.png'
live player 'shot 640'
live builder 'quit'
wait "$pid"
pid=
test ! -s "$dir/log"
