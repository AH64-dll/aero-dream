#!/usr/bin/env bash
# live-times.sh FOLDER "command"...: starts a game without a window, and says how long each live command takes and how much it answers.
b=target/release; G=$1; shift; mkdir -p "${G:?}/.aero"; rm -f "$G/.aero/live"
($b/aero-run $G --hidden --no-guard --gpu ${GPU:-fast} > $G/.aero/run.log 2>&1 &); for i in $(seq 100); do [ -S $G/.aero/live ] && break; sleep .05; done
for c in "$@"; do s=$(date +%s%N); o=$(timeout 10 $b/aero live $G t builder -- "$c" 2>&1); e=$?; t=$(( ($(date +%s%N)-s)/100000 )); echo "[$((t/10)).$((t%10)) ms, $(echo "$o" | wc -c) bytes] $c"; echo "$o" | cut -c1-300 | head -12; [ $e = 124 ] && { gdb -p $(pgrep -f "aero-run $G" | head -1) -batch -ex "bt 14" 2>/dev/null | grep "^#" | cut -c1-220; break; }; done; pkill -f "aero-run $G"; cat $G/.aero/run.log
