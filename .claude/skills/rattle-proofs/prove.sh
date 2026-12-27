#!/bin/bash
# prove.sh FOLDER [OPTION]...: proves the Rattle crate in FOLDER, which has src/lib.rt or src/main.rt, and may have
# specs/*.antt and proofs/*.antt. Options go to the theorem step, for example --trial or --only PREFIX.
# Every run starts with empty caches, since an old one can make a false proof pass.
set -euo pipefail
crate=$(realpath "$1"); shift
kit=${PROOF_KIT:-$HOME/engine-work/proof-kit}; rattle=${RATTLE:-$HOME/engine-work/sdk/rattle}
[ -d "$kit" ] || { echo "no proof kit in $kit: run make-kit.sh beside this script"; exit 2; }
name=$(basename "$crate" | tr - _)
root=$crate/src/lib.rt; [ -e "$root" ] || root=$crate/src/main.rt
[ -e "$root" ] || { echo "no src/lib.rt or src/main.rt in $crate"; exit 2; }
cd "$kit"
made=bazel-out/k8-fastbuild/bin/external/rattle+
out=$(mktemp -d "${TMPDIR:-/tmp}/prove.XXXXXX"); trap 'rm -r -- "$out"' EXIT
export GLIBC_TUNABLES=glibc.malloc.top_pad=67108864:glibc.malloc.tcache_count=1000
common=(--threads "${THREADS:-8}" --logic-hashes $made/bazel/logic.hashes --checked-logic $made/bazel/checked_logic)
while read -r library folder; do common+=(--logic "$library=$folder"); done < logic.list
for c in core os access global alloc heap std; do common+=(--contracts $made/library/$c/$c.contracts); done
files=()
for part in "specs --spec" "proofs --antt"; do
  read -r folder option <<< "$part"; [ -d "$crate/$folder" ] || continue
  while read -r f; do files+=("$option" "$f=$crate/$folder/$f"); done < <(cd "$crate/$folder"; find . -name '*.antt' -printf '%P\n' | sort)
done
"$rattle" theorem --crate-name "$name" --output "$out/$name.theorem" "${common[@]}" \
  --interface $made/library/core/core.rti --interface $made/library/std/std.rti "${files[@]}" --untracked "$@" "$root"
case " $* " in *" --trial "*|*" --only "*|*" --unproved-module "*) echo "tried, NOT a full proof: $name"; exit;; esac
"$rattle" typing --crate-name "$name" --output "$out/$name.typing" "${common[@]}" "$out/$name.theorem"
echo "proved: $name"
