#!/usr/bin/env bash
# check-window.sh fast|integrated: a game in a window of a desktop that nobody sees, played with keyboard and mouse. The
# window must show the game, W must walk, F11 fill the screen, and the button in its corner end the program.
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd); cd "$root"
if [ "${AERO_HIDDEN:-}" != 1 ]; then
    command -v kwin_wayland >/dev/null || { echo "skipped: no kwin_wayland to make a hidden desktop with"; exit 0; }
    exec scripts/hidden-desktop.sh "$0" "$@"
fi
bin=${CARGO_TARGET_DIR:-target}/release; out=$(mktemp -d "${TMPDIR:-/tmp}/aero-window.XXXX"); bad=0
fail() { echo "FAILED: $1"; bad=1; }
cat >"$out/start.aero" <<'S'
add sun sky hour=11
add floor place position=0,-0.5,0 scale=200,1,200 model shape=box material color=0.4,0.4,0.36 roughness=0.95 body kind=0
add hero place position=0,1,0 walker controls mover
add eye place parent=hero position=0,0.7,0 camera
add mark place position=0,2,-14 scale=6,4,1 model shape=box material color=0.9,0.05,0.05
S
timeout 60 "${RUN:-$bin/aero-run}" "$out" --shaders shaders --validate --gpu "${1:-fast}" >"$out/log" 2>&1 & run=$!
for _ in {1..150}; do [ -S "$out/.aero/live" ] && break; sleep .1; done
# Whether a pixel of a picture is like that.
lit() { python3 -c "import sys; from PIL import Image; r, g, b = Image.open(sys.argv[1]).getpixel(($2, $3)); sys.exit(not ($4))" "$1"; }
say() { timeout 10 "$bin/aero" live "$out" test builder -- "$1"; }
sleep 1
for _ in {1..20}; do
    python3 scripts/see.py "$out/first.png"; lit "$out/first.png" 960 480 "r > 90 and r > 2 * g" && break; sleep .4
done
at() { say "get hero.place.position" | cut -d, -f"$1"; }
z=$(at 3)
python3 scripts/hands.py "wait 0.3, at 960 560, wait 0.1, click, wait 0.2, key w 1, wait 0.3"
awk "BEGIN { exit !($(at 3) < $z - 1.5) }" || fail "W didn't walk: from $z to $(at 3)"
turn=$(say "get hero.place.rotation")
python3 scripts/hands.py "wait 0.3, move 300 0, wait 0.2"; [ "$turn" != "$(say "get hero.place.rotation")" ] || fail "the mouse didn't turn"
python3 scripts/hands.py "wait 0.3, key f11, wait 0.7"; python3 scripts/see.py "$out/full.png"
lit "$out/full.png" 5 1075 "r + g + b > 60" || fail "F11 didn't fill the screen"
python3 scripts/hands.py "wait 0.3, key f11, wait 0.5, key escape, wait 0.4, at 1582 176, wait 0.2, click, wait 0.5"
for _ in {1..30}; do kill -0 $run 2>/dev/null || break; sleep .1; done
if kill -0 $run 2>/dev/null; then fail "the window didn't close"; python3 scripts/see.py "$out/last.png"; kill $run; fi
wait $run || fail "it ended with an error"
lit "$out/first.png" 960 480 "r > 90 and r > 2 * g" || fail "the window doesn't show the game"
grep -E "VUID|panicked|ERROR" "$out/log" && bad=1
echo "in $out"; exit $bad
