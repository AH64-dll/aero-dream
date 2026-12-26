#!/usr/bin/env bash
# check-view.sh FOLDER fast|integrated [WIDTH HEIGHT]: moving pictures for other programs, how many and how late.
set -uo pipefail
cd "$(dirname "$0")/.."; game=$1 gpu=$2; shift 2
mkdir -p "$game/.aero"; bin=target/release
"${RUN:-$bin/aero-run}" "$game" --hidden --no-guard --validate --gpu "$gpu" >"$game/.aero/view.log" 2>&1 & p=$!
for _ in {1..150}; do [ -S "$game/.aero/live" ] && break; sleep .1; done
timeout 20 $bin/examples/watch "$game" "$@"; code=$?
sleep 3.5; ls /dev/shm/aero-view-* 2>/dev/null && { echo "the view is still there"; code=1; }
"$bin/aero" live "$game" try builder -- "perf; quit"; wait $p || code=1
grep -E "ERROR|VUID|panicked" "$game/.aero/view.log" && code=1
exit $code
