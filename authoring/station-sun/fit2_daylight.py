"""Replay a geometry-validated station-specific solar choice. No scene object is modified."""
from pathlib import Path
import json,sys
def apply(src,dst):
 d=json.loads(src.read_bytes());o={r['id']for r in d['objects']};assert 'cast-station-portal-1'in o and 'station-return-1-01'in o,'expected B19 or later station portal';g=d['lights']['daylight'];assert len(g.get('far_shadow',[]))==4,'requires existing far daylight cascade';d['lights']['sun_direction']=[-.588024,-.794627,.150979];g.update(center=[-.4,1.35,-3.6],span=9.5,strength=.98,softness=.19,glazing_through=.58);b=json.dumps(d,ensure_ascii=False,separators=(',',':'),allow_nan=False).encode();assert len(b)<2**21-512;dst.parent.mkdir(parents=True,exist_ok=True);dst.write_bytes(b)
if __name__=='__main__':apply(*map(Path,sys.argv[1:]))
