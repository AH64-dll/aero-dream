#!/usr/bin/env bash
# Makes neutral.amov from files of 100STYLE: cook.sh FOLDER. The numbers are those of its Frame_Cuts.csv.
cd "$(dirname "$0")/.." && r=$1 && cargo run --release -q -p aero-anim --example cook_motions -- --look-up 18 motions/neutral.amov \
  "$r/Neutral_BR.bvh:338:5481" "$r/Neutral_BW.bvh:380:8235" "$r/Neutral_FR.bvh:357:4227" "$r/Neutral_FW.bvh:327:7445" \
  "$r/Neutral_ID.bvh:655:1555" "$r/Neutral_SR.bvh:340:3066" "$r/Neutral_SW.bvh:354:5730" "$r/Neutral_TR1.bvh:304:6775" \
  "$r/Crouched_FW.bvh:430:6762" "$r/Crouched_ID.bvh:568:1250"
