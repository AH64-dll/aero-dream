#!/bin/bash
set -eu
W=/workspace/scratch/bc0f2aea89ea/aero-fidelity-production
S=$W/scope-r7/source/rattle-port
. /workspace/scratch/bc0f2aea89ea/aero-build-support/env.sh
N=$1; D="$W/project-$N"; ST="$W/stage-$N"
python3 "$S/compat.py" "$D" > "$W/build-$N.log" 2>&1
cd "$D"; CARGO_TARGET_DIR="$D/target" cargo build --offline -p aero_lab_graphical -p release_descriptor >> "$W/build-$N.log" 2>&1 || { tail -65 "$W/build-$N.log"; exit 1; }
mkdir -p "$ST"; cp -a "$S/distribution/resources" "$ST/resources"; cp "$D/target/debug/aero_lab_graphical" "$ST/"
ID=$(cd "$S" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum | cut -c1-40)
"$D/target/debug/release_descriptor" "$ID" "$S" "$ST/resources" "$ST/aero-release.json"
python3 "$W/working/tools/capture.py" "$ST/aero_lab_graphical" "${SCENES_DIR:-$W/working/scenes}" "$W/capture-$N" --frames 31
