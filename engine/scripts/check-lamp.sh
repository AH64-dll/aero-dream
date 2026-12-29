#!/usr/bin/env bash
# From engine/, after building aero and aero-run in release mode. On Windows, in Git Bash.
set -euo pipefail
. scripts/system.sh
bin=${CARGO_TARGET_DIR:-target}/release
dir=$(temp lamp)
echo "Scratch captures and validation log in $dir"
cp fixtures/lamp/* "$dir/"
"$bin/aero-run" "$dir" --hidden --no-guard $validate --gpu "${1:-fast}" >"$dir/log" 2>&1 &
pid=$!
cleanup() {
    if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || true; fi
    cat "$dir/log"
}
trap cleanup EXIT
answers "$dir" "$pid"
live() { timeout 20 "$bin/aero" live "$dir" test "$1" -- "$2"; }
live player 'play jump' | grep 'lamp ahead'
live player 'shot 640'
live builder 'set wall.model.material=glass'
live player 'shot 640'
test -s "$dir/.aero/shot-1.png"
test -s "$dir/.aero/shot-2.png"
python3 scripts/picture.py differ "$dir/.aero/shot-1.png" "$dir/.aero/shot-2.png"
live builder 'set lamp.model.shape=missing.glb'
live player 'shot 640' | grep 'missing.glb'
live player 'play jump'
(live builder 'log' 2>&1 || true) | grep 'ERROR loading asset: missing.glb'
live builder 'set lamp.model.shape=signal-lamp.glb'
live player 'play jump' | grep 'lamp ahead'
live builder 'set wall.model.material=tiles'
live builder 'set tiles.material.image=signal-lamp.glb'
live player 'shot 640' | grep 'signal-lamp.glb'
live builder 'set tiles.material.image=garden-stack.png'
live player 'shot 640'
if cmp -s "$dir/.aero/shot-4.png" "$dir/.aero/shot-5.png"; then exit 1; fi
live builder 'quit'
wait "$pid"
pid=
if grep -vE "ERROR loading asset|^shaders " "$dir/log"; then exit 1; fi
