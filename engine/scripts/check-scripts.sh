#!/usr/bin/env bash
# Run from engine/. Use unique files because the dynamic loader caches paths.
set -euo pipefail
ulimit -c 0
bin=${CARGO_TARGET_DIR:-target}/release
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cargo build --offline --release -p script-check
for variant in good fast panics hangs nan wild late; do
    flags=module
    if [[ $variant != good ]]; then flags+=",$variant"; fi
    cargo build --offline --release -p script-demo --features "$flags"
    cp "$bin/libscript_demo.so" "$dir/$variant.so"
done
printf 'not a module' > "$dir/alien.so"
AERO_CHECK_GUARDED="$dir/guarded" timeout 40 "$bin/script-check" "$dir"/{good,fast,panics,hangs,nan,wild,alien}.so
timeout 15 "$bin/script-check" --rescue "$dir/state" "$dir/good.so" "$dir/late.so"
