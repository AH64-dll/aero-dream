#!/bin/sh
set -eu
H=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
if [ "$#" -ne 1 ]; then printf '%s\n' 'Usage: ./Render.sh /path/to/NEW-output-directory';exit 2;fi
if [ -e "$1" ]; then echo 'Choose a new output directory; existing work is never replaced.' >&2;exit 2;fi
exec python3 "$H/tools/movie.py" "$H/aero_lab_graphical" "$H/scenes" "$1" --hd --workers 2 --sound "$H/audio/Aero-Ambience-12.5s.wav"
