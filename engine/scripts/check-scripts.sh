#!/usr/bin/env bash
# Run from engine/, on Linux or in Git Bash. Each build gets its own file because the loader caches paths.
set -euo pipefail
# Broken scripts crash on purpose. They needn't leave dumps.
ulimit -c 0 2>/dev/null || true
target=${CARGO_TARGET_DIR:-target}
bin=$target/release
case "$(uname -s)" in
    MINGW* | MSYS*) built=script_demo.dll kind=dll dir=$(cygpath -m "$(mktemp -d)") ;;
    *) built=libscript_demo.so kind=so dir=$(mktemp -d) ;;
esac
trap 'rm -rf "$dir"' EXIT
cargo build -q --offline --release -p script-check
for variant in good fast panics hangs nan wild late stuck; do
    flags=module
    if [[ $variant != good ]]; then flags+=",$variant"; fi
    cargo build -q --offline --release -p script-demo --features "$flags"
    cp "$bin/$built" "$dir/$variant.$kind"
done
printf 'not a module' > "$dir/alien.$kind"
# The two checks don't depend on each other, but the first one measures times. So they take turns.
AERO_CHECK_GUARDED="$dir/guarded" timeout 40 "$bin/script-check" \
    "$dir"/{good,fast,panics,hangs,nan,wild,alien}."$kind"
# A crash and an endless loop, long after the trial. The supervisor waits 10 s for the loop.
timeout 15 "$bin/script-check" --rescue "$dir/state" "$dir/good.$kind" "$dir/late.$kind" &
crash=$!
timeout 25 "$bin/script-check" --rescue "$dir/state-2" "$dir/good.$kind" "$dir/stuck.$kind"
wait "$crash"
