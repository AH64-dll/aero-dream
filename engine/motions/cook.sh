#!/usr/bin/env bash
# Makes neutral.amov and moves.amov: cook.sh 100STYLE_FOLDER CMU_FOLDER, both with .bvh files. The numbers are those of 100STYLE's
# Frame_Cuts.csv. The first frame of the others is a T.
cd "$(dirname "$0")/.."; r=$1; c=$2; runs=()
for t in 127_03 127_04 127_05 127_06 127_07 127_08 127_09 127_10 127_11 127_12 127_15 127_16 127_17 127_18 127_19 127_20 128_02 \
  128_03 128_05 128_06 128_07 128_08 16_35 16_36 16_37 16_38 16_39 16_40 16_41 16_42 16_43 16_44 16_45 16_46 16_48 16_49 \
  16_50 16_51 16_52 16_53 16_54 16_55 16_56 16_57 09_01 09_06 141_03 143_01 143_02 143_03; do
  runs+=("neutral_$t=$c/$t.bvh:1")
done
cargo run --release -q -p aero-anim --example cook_motions -- motions/neutral.amov --look-up 18 \
  "$r/Neutral_BR.bvh:338:5481" "$r/Neutral_BW.bvh:380:8235" "$r/Neutral_FR.bvh:357:4227" "$r/Neutral_FW.bvh:327:7445" \
  "$r/Neutral_ID.bvh:655:1555" --mirror "$r/Neutral_SR.bvh:340:3066" "$r/Neutral_SW.bvh:354:5730" "$r/Neutral_TR1.bvh:304:6775" --plain \
  "$r/Crouched_FW.bvh:430:6762" "$r/Crouched_ID.bvh:568:1250" \
  --look-up 10 --mirror "${runs[@]}"
cargo run --release -q -p aero-anim --example cook_motions -- motions/moves.amov --look-up 10 --rises \
  "vault=$c/127_25.bvh:46:150" "hurdle=$c/127_33.bvh:64:150" "roll=$c/127_23.bvh:46:215" "duck=$c/127_29.bvh:37:163" \
  --in 1.7 "climb=$c/81_14.bvh:1880:1250" "leap=$c/49_04.bvh:140:222" --in 1.1 --upright 0.7 "pull=$c/01_12.bvh:500:690" \
  --in 1.9 "up_front=$c/139_16.bvh:140:430" --in 2.1 "up_back=$c/140_08.bvh:200:640"
