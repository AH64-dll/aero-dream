#!/bin/bash
# make-kit.sh: copies what proofs need out of the complete toolchain on the DATA drive, which it only reads.
# 1.2 GB, or about half with the compression of btrfs. Everything must be of the version of ~/engine-work/sdk/rattle.
set -euo pipefail
fresh=${1:-/run/media/amrhares/DATA/engine/runs/3237c149/A/fresh}
kit=${PROOF_KIT:-$HOME/engine-work/proof-kit}
source=$fresh/aero-rattle-upstream; cache=$fresh/cache/067fe92e98347cc1b36b60e5748397ee
made=bazel-out/k8-fastbuild/bin/external/rattle+; table=external/rattle++call_table+call_table
cmp "$source/rattle/build/rattle" "$HOME/engine-work/sdk/rattle"
[ ! -e "$kit" ] || { echo "$kit is already there"; exit 1; }
mkdir -p "$kit"; btrfs property set "$kit" compression zstd 2>/dev/null || true
cd "$kit"; mkdir -p external/rattle+/antt $table $made/bazel docs
copy() { cp -rL --no-preserve=mode "$@"; }
copy "$source"/rattle/antt/{lib,port} external/rattle+/antt/
copy "$source/rattle/logic" external/rattle+/
copy "$cache/$table/src" $table/
copy "$cache/execroot/_main/$made"/bazel/{logic.hashes,checked_logic} $made/bazel/
for c in core os access global alloc heap std; do
  mkdir -p $made/library/$c
  copy "$cache/execroot/_main/$made/library/$c/$c".{rti,rtc,rtb,contracts,contracts.below,contracts.layouts} $made/library/$c/
done
copy "$source"/rattle/docs "$source"/{LICENSE,NOTICE} docs/
copy "$source/antt/docs/primer.md" docs/antt-primer.md
# The libraries of the logic in the order in which the steps want them, from the log of the first proof.
grep -m1 -A6 "Checking the theorem of //canary:boundary_canary'" "$fresh/good.log" | grep -oP "(?<=--logic ')[^']+" | tr = ' ' > logic.list
[ "$(wc -l < logic.list)" = 41 ]
echo "made $kit"
