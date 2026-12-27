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
  "$r/Neutral_BW.bvh:380:8235" "$r/Neutral_FR.bvh:357:4227" "$r/Neutral_FW.bvh:327:7445" \
  "neutral_wb=$r/Neutral_FW.bvh:3400:327" "neutral_bb=$r/Rushed_FW.bvh:3265:343" "neutral_br=$r/Neutral_FR.bvh:2000:357" \
  "$r/Neutral_ID.bvh:655:1555" --mirror "$r/Neutral_SR.bvh:340:3066" "$r/Neutral_SW.bvh:354:5730" "$r/Neutral_TR1.bvh:304:6775" --plain \
  "$r/Crouched_FW.bvh:430:6762" "$r/Crouched_ID.bvh:568:1250" \
  --look-up 10 --mirror "${runs[@]}" "neutral_bw2=$c/16_47.bvh:410:5"
cargo run --release -q -p aero-anim --example cook_motions -- motions/moves.amov --look-up 10 --rises \
  "vault=$c/127_25.bvh:46:150" "hurdle=$c/127_33.bvh:64:150" "roll=$c/127_23.bvh:46:215" "duck=$c/127_29.bvh:37:163" \
  --in 1.7 "climb=$c/81_14.bvh:1880:1250" "leap=$c/49_04.bvh:140:222" --in 1.1 --upright 0.7 "pull=$c/01_12.bvh:500:690" \
  --in 1.9 "up_front=$c/139_16.bvh:140:430" --in 2.1 "up_back=$c/140_08.bvh:200:640" \
  --stays --other-side --facing -35 --loop 0.3 "wave=$c/143_25.bvh:181:361" --loop 0.3 "cheer=$c/143_25.bvh:401:560" \
  --loop 0.3 "guard=$c/13_17.bvh:37:217" "block=$c/144_07.bvh:80:155:210:255" \
  "punch=$c/143_23.bvh:40:115" --facing -15 "punch2=$c/143_23.bvh:110:190" "punch3=$c/143_23.bvh:190:290" \
  --facing 5 "kick=$c/143_24.bvh:560:692" --facing 5 "kick2=$c/143_24.bvh:250:370" \
  --facing 10 "slash1=$c/02_07.bvh:140:300" --facing -50 "slash2=$c/02_07.bvh:1240:1420" --facing -40 "slash3=$c/02_07.bvh:1560:1740" \
  --facing 50 "aim=$c/79_96.bvh:115:245:385:480" "throw=$c/33_01.bvh:461:600" --facing -35 "pickup=$c/137_27.bvh:616:860" \
  "sit=$c/14_31.bvh:150:370:800:961" "drink=$c/13_09.bvh:1:530" --loop 0.4 "talk=$c/18_08.bvh:1171:1600" \
  "yawn=$c/143_30.bvh:12" --loop 0.4 "laugh=$c/13_14.bvh:451:900" "cry=$c/79_72.bvh:31:200:600:661" \
  --loop 0.3 "dance=$c/143_35.bvh:91:631" --loop 0.3 "dance2=$c/141_12.bvh:91:500" \
  --afloat --loop 0.3 "swim=$c/125_06.bvh:2100:2820" --loop 0.3 "swim_breast=$c/126_05.bvh:340:860" \
  --loop 0.3 "swim_back=$c/126_01.bvh:760:1240"
