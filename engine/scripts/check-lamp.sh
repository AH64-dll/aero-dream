#!/usr/bin/env bash
# From engine/, after building aero and aero-run in release mode. On Windows, in Git Bash.
# AERO_VALIDATE= (empty) leaves out Vulkan's validation layer, for machines that don't have it.
set -euo pipefail
bin=${CARGO_TARGET_DIR:-target}/release
dir=$(mktemp -d)
case "$(uname -s)" in MINGW* | MSYS*) dir=$(cygpath -m "$dir") ;; esac
echo "Scratch captures and validation log in $dir"
cp fixtures/lamp/* "$dir/"
"$bin/aero-run" "$dir" --hidden --no-guard ${AERO_VALIDATE---validate} --gpu "${1:-fast}" >"$dir/log" 2>&1 &
pid=$!
cleanup() {
    if [[ -n $pid ]]; then kill "$pid" 2>/dev/null || true; fi
    cat "$dir/log"
}
trap cleanup EXIT
for i in {1..200}; do
    test -e "$dir/.aero/live" && break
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
# What is broken isn't drawn, but the rest of the picture is.
live player 'shot 640'
live player 'play jump' | grep 'see: wall ahead 4.0m |'
(live builder 'log' 2>&1 || true) | grep 'ERROR loading asset: missing.glb'
live builder 'set lamp.model.shape=signal-lamp.glb'
live player 'play jump' | grep 'lamp ahead'
live builder 'set wall.model.material=tiles'
live builder 'set tiles.material.image=signal-lamp.glb'
live player 'shot 640'
(live builder 'log' 2>&1 || true) | grep 'ERROR loading asset: signal-lamp.glb.*picture'
live builder 'set tiles.material.image=garden-stack.png'
live player 'shot 640'
if cmp -s "$dir/.aero/shot-4.png" "$dir/.aero/shot-5.png"; then exit 1; fi
live builder 'quit'
wait "$pid"
pid=
test ! -s "$dir/log"
