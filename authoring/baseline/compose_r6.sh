#!/bin/bash
set -euo pipefail
W=/workspace/scratch/bc0f2aea89ea/aero-fidelity-production; BASE=/tmp/aero-fidelity-loop/restore/Aero-Dream-Five-Places-Internal-B16
G=/tmp/aero-fidelity-loop/workers/geom-resume; A=/tmp/aero-fidelity-loop/workers/actors-b19; L=/tmp/aero-fidelity-loop/workers/light/deliver; M=/tmp/aero-resume-materials/photomats; B=/tmp/aero-resume-materials/botanical
O="$W/$1"; mkdir -p "$O"/{geom,scene-actors,maps,scenes}
cp "$BASE"/scenes/*.json "$O/geom/"; cp "$G"/g49/{01,02,05}.json "$O/geom/"
cp "$G"/tea/02.json "$O/geom/"; cp "$G"/harbor/03.json "$O/geom/"; python3 "$G/station_sill.py" "$G/g49/01.json" "$O/geom/01.json"
python3 "$W/author/roof_hotel.py" "$BASE/scenes/04.json" "$O/geom/04.json"; python3 "$W/author/coast_meadow.py" "$G/g49/05.json" "$O/geom/05.json"
python3 "$W/author/optical_presets.py" "$O/geom"; cp "$O/geom/"*.json "$O/scene-actors/"; python3 "$A/patch.py" apply "$O/geom" "$O/scene-actors" "$A/actors.json"
python3 "$M/author_surfaces.py" attach "$M/tiles" "$O/scene-actors" "$O/maps" > "$O/mapstats.txt"
python3 "$B/bamboo.py" apply "$B/asset/moso-blade.surface.json" "$O/maps/01.json" "$O/maps/01.json"
cp "$O/maps/"*.json "$O/scenes/"; python3 "$L/adopt.py" "$O/maps" "$O/scenes" --shots 2,3,4
python3 "$L/cove_lamps.py" "$O/scenes/03.json" --wet
python3 "$W/author/shore_shelf.py" "$O/scenes/05.json" "$O/scenes/05.json"
python3 "$W/author/adopt_r5.py" "$O/scenes" "$W/freeze-r4/scenes"

python3 "$B/crown.py" apply "$B/crown-asset3" "$O/scenes/05.json" "$O/scenes/05.json"
