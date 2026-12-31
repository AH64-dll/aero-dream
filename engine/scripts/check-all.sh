#!/usr/bin/env bash
# Everything that must hold before a change is kept. About five minutes. `check-all.sh quick` leaves out the games.
# `ONLY="people sea" check-all.sh` runs just these scenes with what is built.
set -uo pipefail
cd "$(dirname "$0")/.."; . scripts/system.sh
unset CARGO_TARGET_DIR
# Logs of earlier runs go after a day. The smaller checks put theirs next to these.
find "${TMPDIR:-/tmp}" -maxdepth 1 -name 'aero-check.*' -user "$USER" -mtime +0 -exec rm -rf {} + 2>/dev/null || true
bad=0; out=$(temp check); mkdir "$out/old"; echo "logs in $out"; export TMPDIR=$out
say() { if [ "$2" = 0 ]; then echo "ok      $1"; else echo "FAILED  $1"; bad=1; fi; }
part() { local name=$1; shift; [ -n "${ONLY:-}" ] && [[ $name != *pictures ]] && return; "$@" >"$out/$name" 2>&1; say "$name" $?; }
part build cargo build --offline --release --workspace
part rustc python3 scripts/test.py
# Rattle, the second compiler, works on Linux only.
has_rattle=1; [ -z "$is_windows" ] && [ -e .aero/sdk ] || has_rattle=
[ -n "$has_rattle" ] && part rattle cargo aero rattle
[ -n "$has_rattle$is_windows" ] || echo "skipped rattle: no SDK. \`cargo aero sdk\` fetches it"
part shaders cargo aero shaders $([ -n "$is_windows" ] || echo --validate)
[ "${1:-}" = quick ] && exit $bad
[ -z "$has_rattle" ] || part rattle-build cargo aero build aero-run --release
part scripts scripts/check-scripts.sh
part crashes python3 scripts/check-game.py
part plays python3 scripts/check-play.py
# A finished game starts from its own folder, with its code and without the engine's tools.
cp -r games/chase "$out/shipped"; part ship target/release/aero ship "$out/shipped"
for gpu in fast integrated; do
    part lamp-$gpu scripts/check-lamp.sh $gpu
    part animation-$gpu scripts/check-animation.sh $gpu
    part window-$gpu scripts/check-window.sh $gpu
done
[ -z "$has_rattle" ] || part window-rattle env RUN=.aero/bin/aero-run scripts/check-window.sh fast
# Two programs play one game: the host made by rustc, the guest by Rattle.
second=.aero/bin/aero-run; [ -n "$has_rattle" ] || second=target/release/aero-run
part together env RUN=target/release/aero-run RUN2=$second scripts/check-together.sh fast
boom=$(for i in {0..11}; do echo "set b${i}_a.blast.go=1"; echo "set b${i}_b.blast.go=1"; done)
for game in games/chase games/platformer fixtures/scenes/sea fixtures/scenes/mist fixtures/scenes/street fixtures/scenes/hills fixtures/scenes/fog fixtures/scenes/glass fixtures/scenes/tank fixtures/scenes/figures fixtures/scenes/people fixtures/scenes/shapes fixtures/scenes/marks fixtures/scenes/materials fixtures/scenes/lens fixtures/scenes/drawn fixtures/scenes/lamps2d fixtures/scenes/town fixtures/scenes/weather fixtures/scenes/menu games/embers games/showcase games/tiles games/valley games/reality; do
    name=$(basename $game); [[ -n "${ONLY:-}" && " $ONLY " != *" $name "* ]] && continue
    cp -r $game "$out/$name.game"; rm -rf "$out/$name.game/.aero"
    more=""; [ "$name" = street ] && more=$boom
    [[ "$name" = valley || "$name" = reality ]] && more="ui press Play"
    [ "$name" = drawn ] && more="set sun.look.bands=3 sun.look.line=2 sun.look.pixels=200 sun.look.shake=0.5"
    for gpu in fast integrated rattle norays old; do
        [ $gpu = rattle ] && [ -z "$has_rattle" ] && continue
        run=target/release/aero-run; to=$gpu; extra=""
        if [ $gpu = rattle ]; then run=.aero/bin/aero-run; to=integrated; fi
        # An old program that reads new shaders hangs the graphics card.
        if [ $gpu = rattle ] && [ -n "$(find crates shaders -newer .aero/bin/aero-run -type f -print -quit)" ]; then echo "skipped $name-rattle: build it first with cargo aero build aero-run --release"; continue; fi
        # As on a card that can't trace rays.
        if [ $gpu = norays ]; then to=fast; extra=--no-rays; fi
        # As on one that has no mesh shaders either.
        if [ $gpu = old ]; then to=fast; extra="--no-mesh --no-rays"; fi
        EXTRA=$extra RUN=$PWD/$run scripts/try.sh "$out/$name.game" $to builder "step 2t
$more
step 30t
shot 640" player "play wait 0.5s" builder "perf" >"$out/$name-$gpu" 2>&1; code=$?
        grep -qE "ERROR|VUID|panicked" "$out/$name-$gpu" && code=1
        # What an old card draws must look like what a newer one draws without rays.
        shot=$out/$name-$gpu.png; [ $gpu = old ] && shot=$out/old/$name-norays.png
        cp "$out/$name.game/.aero/shot-1.png" "$shot" 2>/dev/null || code=1
        say "$name-$gpu  $(grep -oE '^(tick|gpu) [0-9.]+ (us|ms)' "$out/$name-$gpu" | tr '\n' ' ')" $code
    done
done
# Whether the pictures still look as they did. After a change that you looked at and want: `aero pictures FOLDER --keep`.
part pictures target/release/aero pictures "$out"
[ -n "$(ls "$out/old")" ] && part old-pictures target/release/aero pictures "$out/old"
grep -hE "^(slower|faster):|differs|nothing is kept" "$out/pictures" "$out/old-pictures" | sed "s/^/        /"
exit $bad
