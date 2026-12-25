#!/usr/bin/env bash
# WSL Debian / Linux x86-64. Every invocation gets isolated, disposable state.
set -euo pipefail
root=$(cd "$(dirname "$0")" && pwd)
build=$(mktemp -d /var/tmp/aero-audit.XXXXXXXX)
echo "Audit workspace $build"
python3 "$root/compat.py" "$build"
rev=$(cd "$root"; find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1)
cd "$build"
export RUSTC_BOOTSTRAP=session LIBGL_ALWAYS_SOFTWARE=1 SDL_AUDIODRIVER=dummy
cargo build --offline --message-format short >build.log 2>&1 || { tail -40 build.log; exit 1; }
cargo test --offline -p cases_dev -p verification -p cases_xtask >unit.log 2>&1
cd target/debug
mkdir logs
echo "$rev" >logs/source.sha256
./release_descriptor "$rev" "$root" "$PWD/resources" aero-release.json
run(){
 local name=$1
 shift
 timeout 120 "$@" >"logs/$name.log" 2>&1 || { cat "logs/$name.log"; return 1; }
 echo "PASS $name"
}
run cases xvfb-run -a ./audit
for t in context_probe adventure_smoke adventure_held active_room cell_residency; do run "$t" "./$t"; done
run peer_contracts ./peer_contracts resources/scenarios/lobby-normal.tsv
run cook_peer ./cook_peer peer-cache
run pressure ./cell_pressure resources/fixtures/content/src/sceneart
for t in fog_probe optics_probe chapter_probe cook_review review_bs4; do run "$t" "./$t" "$t-out"; done
for t in failed_readback_does_not_publish interrupted_publication stale_writer_torn_write_and_explicit_recovery defeat_retry_and_single_reward_survive_generations incompatible_progress_is_preserved_for_explicit_recovery; do run "$t" ./storage_case_runner "$t"; done
run device_probe xvfb-run -a ./device_probe
run inspect ./aero_app_headless inspect
run lobby ./aero_app_graphical demo --ticks 80 --capture lobby.ppm --at 40 --trace trace.ndjson
run replay ./aero_app_headless adventure-demo --until 660 --save mid.json
run resume ./aero_app_headless adventure-demo --load mid.json --until 1331
run uninterrupted ./aero_app_headless adventure-demo --until 1331
python3 - <<'PY'
import json
a,b=[json.load(open('logs/'+k+'.log')) for k in ('resume','uninterrupted')]
assert a['final']==b['final'] and a['saved_states'][-1]==b['saved_states'][-1]
PY
run desktop xvfb-run -a ./aero_app adventure --size 640x360 --replay resources/fixtures/gameplay/adventure/scripted-normal.csv --stop 90 --uncapped --trace live.csv
if ./cook_peer >logs/missing-argument.log 2>&1; then exit 1; else test "$?" = 2; fi
grep -q 'usage:' logs/missing-argument.log
if ./aero_app_headless demo --capture rejected.ppm >logs/headless-refusal.log 2>&1; then exit 1; fi
grep -q aero_app_graphical logs/headless-refusal.log
test ! -e rejected.ppm
echo "Functional checks passed. Logs in $PWD/logs"
if [[ ${1:-} == --benchmark ]]; then
 (cd "$build"; cargo build --offline --release -p render_scale >perfbuild.log 2>&1)
 cp ../release/render_scale ./render_optimized
 timeout 420 ./render_optimized >logs/performance.json
 echo "Timing results in $PWD/logs/performance.json. Check individual pass fields."
fi
