#!/usr/bin/env bash
# Run from engine/ with the release client and app built. On Windows, in Git Bash.
# AERO_VALIDATE= (empty) leaves out Vulkan's validation layer, for machines that don't have it.
set -euo pipefail
bin=${CARGO_TARGET_DIR:-target}/release
dir=$(mktemp -d)
python=python3
case "$(uname -s)" in MINGW* | MSYS*) dir=$(cygpath -m "$dir") python=python ;; esac
echo "Animation captures and validation log in $dir"
cp fixtures/lamp/* "$dir/"
# Give the temporary model a second named clip sharing the same keys.
# Paused cursors at different times isolate blending from playback.
"$python" - "$dir/signal-lamp.glb" <<'GLB'
import json, struct, sys
from pathlib import Path
path = Path(sys.argv[1])
data = path.read_bytes()
end = 20 + struct.unpack_from('<I', data, 12)[0]
model = json.loads(data[20:end])
lower = dict(model['animations'][0], name='lower')
lower['samplers'] = [dict(s, interpolation='STEP') for s in lower['samplers']]
model['animations'].append(lower)
model['animations'].append(dict(model['animations'][0], name='third'))
chunk = json.dumps(model, separators=(',', ':')).encode()
chunk += b' ' * (-len(chunk) % 4)
body = struct.pack('<I', len(chunk)) + b'JSON' + chunk + data[end:]
path.write_bytes(data[:8] + struct.pack('<I', len(body) + 12) + body)
GLB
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
live() { timeout 20 "$bin/aero" live "$dir" test builder -- "$1"; }
shot() { timeout 20 "$bin/aero" live "$dir" viewer player -- 'shot 640'; }
same() { "$python" scripts/same-picture.py "$1" "$2"; }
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
same "$captures/shot-1.png" "$captures/shot-3.png"
same "$captures/shot-2.png" "$captures/shot-4.png"
if same "$captures/shot-1.png" "$captures/shot-2.png"; then exit 1; fi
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
# The picture shows the rest, and the log says what is wrong.
shot
(live log 2>&1 || true) | grep "ERROR loading asset: .*'missing'"
live 'set twin.animator.clip=pulse'
shot
same "$captures/shot-7.png" "$captures/shot-9.png"
live 'set twin.animator.clip=lower'
live 'step 6t'
expect 'get twin.animator.previous' pulse
expect 'get twin.animator.previous_time' 0.5
expect 'get twin.animator.time' 0
shot
live 'save midway'
live 'record fade'
live 'step 3t'
live 'record stop'
shot
live 'load midway'
shot
same "$captures/shot-10.png" "$captures/shot-12.png"
expect 'replay fade' '3 ticks, the same end'
shot
same "$captures/shot-11.png" "$captures/shot-13.png"
live 'step 3t'
shot
# Compare the endpoint with an unfaded reference at the same scene time.
live 'set twin.animator.blend=0'
live 'set twin.animator.clip=pulse'
shot
same "$captures/shot-15.png" "$captures/shot-14.png"
live 'step 1t'
expect 'get twin.animator.blend_elapsed' 0
live 'set twin.animator.speed=-1'
live 'set twin.animator.blend=1'
live 'set twin.animator.time=0.75'
shot
live 'set twin.animator.clip=lower'
shot
same "$captures/shot-16.png" "$captures/shot-17.png"
live 'step 30t'
expect 'get twin.animator.previous' pulse
expect 'get twin.animator.previous_time' 0.25
expect 'get twin.animator.time' 0.5
live 'step 30t'
expect 'get twin.animator.blend_elapsed' 0
expect 'get twin.animator.time' 0
# A live reversal must keep the exact displayed pose until the next tick.
live 'set twin.animator.speed=0'
live 'set twin.animator.time=0.5'
live 'set twin.animator.blend=0.2'
live 'set twin.animator.clip=pulse'
live 'step 3t'
shot
live 'set twin.animator.clip=lower'
shot
same "$captures/shot-18.png" "$captures/shot-19.png"
live 'step 1t'
expect 'get twin.animator.active' lower
expect 'get twin.animator.time' 0.5
expect 'get twin.animator.previous' pulse
shot
# Queue a third clip during the reversed fade and replay across the handoff.
live 'set twin.animator.clip=third'
shot
same "$captures/shot-20.png" "$captures/shot-21.png"
live 'save interrupted'
live 'record interruptions'
live 'step 1t'
expect 'get twin.animator.active' lower
live 'step 1t'
expect 'get twin.animator.active' lower
live 'step 6t'
live 'record stop'
expect 'get twin.animator.active' third
expect 'get twin.animator.previous' lower
expect 'get twin.animator.previous_time' 0.5
shot
live 'load interrupted'
expect 'replay interruptions' '8 ticks, the same end'
shot
same "$captures/shot-22.png" "$captures/shot-23.png"
live 'quit'
wait "$pid"
pid=
test ! -s "$dir/log"
# Compare teal silhouettes, ignoring the sky and the textured background.
"$python" - "$captures" <<'PY'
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
half, late, end = map(tops, [10, 11, 14])
print('Transition top pixels', half, late, end)
assert abs(half[1] - (c[1] + b[1]) / 2) <= 2
assert half[1] < late[1] < end[1] and end == b
before, reverse, queued = map(tops, [18, 20, 22])
print('Interrupted transition top pixels', before, reverse, queued)
assert c[1] < reverse[1] < before[1] < half[1]
assert abs(queued[1] - half[1]) <= 1
assert before[0] == reverse[0] == queued[0] == b[0]
PY
