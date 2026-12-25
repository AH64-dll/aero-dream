#!/usr/bin/env bash
# Run from engine/ with the release client and app built.
set -euo pipefail
bin=${CARGO_TARGET_DIR:-target}/release
dir=$(mktemp -d)
echo "Animation captures and validation log in $dir"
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
live() { timeout 20 "$bin/aero" live "$dir" test builder -- "$1"; }
shot() { timeout 20 "$bin/aero" live "$dir" viewer player -- 'shot 640'; }
expect() {
    local got
    got=$(live "$1")
    if [[ $got != "$2" ]]; then echo "$1 expected $2, got $got" >&2; exit 1; fi
}
expect 'get lamp.animator.time' 0
shot
live 'save initial'
live 'record run'
live 'step 30t'
live 'record stop'
expect 'get lamp.animator.time' 0.5
shot
live 'load initial'
shot
expect 'replay run' '30 ticks, the same end'
shot
captures="$dir/.aero"
cmp "$captures/shot-1.png" "$captures/shot-3.png"
cmp "$captures/shot-2.png" "$captures/shot-4.png"
if cmp -s "$captures/shot-1.png" "$captures/shot-2.png"; then exit 1; fi
live 'set lamp.animator.looping=0'
live 'step 30t'
expect 'get lamp.animator.time' 1
expect 'get lamp.animator.ended' 1
live 'set lamp.animator.speed=-1'
live 'step 30t'
expect 'get lamp.animator.time' 0.5
expect 'get lamp.animator.ended' 0
live 'set lamp.place.position=-0.7,0,0'
live 'add twin place position=0.7,0,0 model shape=signal-lamp.glb material=glass animator clip=pulse speed=0'
shot
live 'step 30t'
expect 'get lamp.animator.time' 0
expect 'get twin.animator.time' 0
shot
live 'set twin.animator.time=0.5'
shot
live 'set twin.animator.clip=missing'
if shot >"$dir/error" 2>&1; then exit 1; fi
grep 'missing clip' "$dir/error"
live 'set twin.animator.clip=pulse'
shot
cmp "$captures/shot-7.png" "$captures/shot-8.png"
live 'quit'
wait "$pid"
pid=
test ! -s "$dir/log"
# Compare teal silhouettes, ignoring the sky and the textured background.
python3 - "$captures" <<'PY'
from pathlib import Path
from PIL import Image
import sys
def tops(i):
    with Image.open(Path(sys.argv[1]) / f'shot-{i}.png') as image:
        rgb=image.convert('RGB')
        return [next(y for y in range(360) if rgb.getpixel((x,y))[1] - rgb.getpixel((x,y))[0] > 95
                     and rgb.getpixel((x,y))[0] < 135) for x in [233,407]]
a,b,c=map(tops,[5,6,7])
print('Top pixels of each instance',a,b,c)
assert a[0]+10 < b[0] and abs(a[1]-b[1]) <= 1
assert c[1]+10 < b[1] and abs(c[0]-b[0]) <= 1
PY
