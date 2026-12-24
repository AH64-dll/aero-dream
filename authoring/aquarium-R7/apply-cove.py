"""Restore the saved authored R7 cove onto an R8-family S3. Follow with current bake_on_final.
Usage: python apply-cove.py input_scene.json output_scene.json /path/to/cove-r7
The R7 recipe requires unbaked input. Remove cached S3 derived values, not geometry/skin/lights.
"""
from pathlib import Path
import json,sys
src,dst,recipe=map(Path,sys.argv[1:4]);sys.path.insert(0,str(recipe))
from gallery_lamplight import apply as lamps
from sculpted_cove_cast1 import apply as cove
d=json.loads(src.read_bytes());ids={m["id"]for m in d['meshes']}
if "gallery-cove" not in ids or "gallery-cove-tank-baffle" in ids:raise SystemExit("Needs original gallery-cove exactly once; cannot apply to absent/already sculpted cove")
sel={"floor-grout","harbor-pier","gallery-cove","gallery-moulded-post","seafoam-gallery-shell","curved-tank-head-and-jamb"}
for m in d["meshes"]:
 if m["id"] in sel:m.pop("sky8",None)
d["lights"].pop("direct_visibility",None)
d=cove(lamps(d,'both'),recipe)
dst.write_text(json.dumps(d,separators=(',',':'),allow_nan=False))
