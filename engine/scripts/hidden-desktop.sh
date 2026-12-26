#!/usr/bin/env bash
# Runs a command on a desktop of its own that nobody sees, so that tests can open windows and press keys while a
# person works: hidden-desktop.sh [--scale 1.5] COMMAND.. In it, scripts/hands.py types and clicks.
set -euo pipefail
scale=1; [ "${1:-}" = --scale ] && { scale=$2; shift 2; }
command -v kwin_wayland >/dev/null || { echo "needs kwin_wayland" >&2; exit 77; }
home=$(mktemp -d -t aero-desk.XXXXXX); chmod 700 "$home"
export XDG_RUNTIME_DIR=$home XDG_CONFIG_HOME=$home/config AERO_HIDDEN=1 KWIN_WAYLAND_NO_PERMISSION_CHECKS=1 KWIN_SCREENSHOT_NO_PERMISSION_CHECKS=1; mkdir -p "$home/config"
unset WAYLAND_DISPLAY DISPLAY
setsid dbus-run-session -- bash -c 'echo "$DBUS_SESSION_BUS_ADDRESS" >"$XDG_RUNTIME_DIR/bus"; exec kwin_wayland "$@"' kwin --virtual --width 1920 --height 1080 --socket aero-desk --no-lockscreen >"$home/log" 2>&1 &
desk=$!
end() {
    kill -- -$desk 2>/dev/null
    for _ in {1..30}; do kill -0 -- -$desk 2>/dev/null || break; sleep 0.1; done
    kill -KILL -- -$desk 2>/dev/null
    rm -rf "${home:?}"
}
trap 'code=$?; set +e; end; exit $code' EXIT
for _ in {1..100}; do [ -S "$home/aero-desk" ] && break; sleep 0.1; done
[ -S "$home/aero-desk" ] || { cat "$home/log" >&2; exit 1; }
export WAYLAND_DISPLAY=aero-desk DBUS_SESSION_BUS_ADDRESS; DBUS_SESSION_BUS_ADDRESS=$(<"$home/bus")
for _ in {1..50}; do busctl --address="$DBUS_SESSION_BUS_ADDRESS" status org.kde.KWin >/dev/null 2>&1 && break; sleep 0.1; done
[ "$scale" = 1 ] || kscreen-doctor "output.1.scale.$scale" >/dev/null
"$@"
