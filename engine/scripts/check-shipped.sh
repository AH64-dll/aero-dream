#!/usr/bin/env bash
# Whether a finished game starts here: check-shipped.sh "PROGRAM [GAME]" [bare]
# With `bare` there is no driver for Vulkan on this computer. Then it has to say so, once, and end by itself.
set -uo pipefail
read -ra program <<<"$1"; bare=${2:-}
case "$(uname -s)" in MINGW* | MSYS*) wait_for() { timeout "$@"; } ;; *) wait_for() { timeout --signal=KILL "$@"; } ;; esac
said=$(mktemp)
wait_for 20 "${program[@]}" --hidden --mute >"$said" 2>&1; code=$?
cat "$said"
if [ -n "$bare" ]; then
    [ "$code" = 1 ] || { echo "FAILED: it ended with $code instead of 1"; exit 1; }
    [ "$(grep -c 'needs a graphics driver with Vulkan 1.3' "$said")" = 1 ] || { echo "FAILED: it doesn't say what it needs, or not once"; exit 1; }
    echo "ok: it says what it needs"
else
    # It plays until somebody ends it.
    [ "$code" = 124 ] || [ "$code" = 137 ] || { echo "FAILED: it ended by itself with $code"; exit 1; }
    ! grep -qE "ERROR|panicked|crashed" "$said" || { echo "FAILED"; exit 1; }
    echo "ok: it plays"
fi
