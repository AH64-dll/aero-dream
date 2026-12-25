#!/bin/sh
# Convenience entry point; place next to aero_explore and the real engine release resources.
set -eu
HERE=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
usage() { printf '%s\n' 'Usage: ./explore.sh station|atrium|aquarium|rooftop|coast [--size 480] [--replay INPUT --capture NEW.ppm]' 'Live controls: W/A/S/D to walk, Q/E turn, Up/Down look, Home levels view, Escape exits.'; }
mode=${1:-station}
case "$mode" in --help|-h|--list) usage;exit 0;; station|01|1) shot=01;;atrium|02|2)shot=02;;aquarium|03|3)shot=03;;rooftop|roof|04|4)shot=04;;coast|05|5)shot=05;;*)usage >&2;exit 2;;esac
if [ "$#" -ge 1 ]; then shift; fi
exec "$HERE/aero_explore" --explore "$HERE/scenes/$shot.json" --walk "$HERE/walk/$shot.walk" --catalog "$HERE/scenes/water-study.aero" "$@"
