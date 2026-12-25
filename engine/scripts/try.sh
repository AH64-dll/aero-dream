#!/usr/bin/env bash
# try.sh FOLDER fast|integrated|software [builder|player "COMMANDS, one per line"]..
# Runs a game hidden with Vulkan validation, sends commands, quits, and prints what the engine said.
# RUN=.aero/bin/aero-run takes the one that Rattle compiled.
# KEEP=1 keeps saves of the run before. EXTRA= gives aero-run more arguments.
set -uo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
bin=${CARGO_TARGET_DIR:-$root/target}/release
game=$1 gpu=$2; shift 2
[ -n "${KEEP:-}" ] || rm -rf "${game:?}/.aero"
mkdir -p "$game/.aero"; log=$game/.aero/try.log
if [ -f "$game/code/lib.rs" ]; then "$bin/aero" do "$game" -- code || exit 1; fi
timeout 300 "${RUN:-$bin/aero-run}" "$game" --hidden --no-guard --validate --gpu "$gpu" ${EXTRA:-} >"$log" 2>&1 & p=$!
for _ in {1..150}; do [ -S "$game/.aero/live" ] && break; kill -0 $p 2>/dev/null || break; sleep .1; done
while [ $# -gt 0 ]; do "$bin/aero" live "$game" try "$1" -- "$2"; shift 2; done
"$bin/aero" live "$game" try builder -- quit
wait $p; code=$?
cat "$log"; echo "exit $code"; exit $code
