"""Keep actual grass under both standing cat foot-contact targets and the concrete under the vending rack.
Run after station geometry (g49 B17), before final hash binding. Idempotent/id-based; no actor transforms."""
import json,sys
from pathlib import Path
def apply(src,out):
 d=json.loads(Path(src).read_bytes());o=next(q for q in d['objects'] if q['id']=='vending-concrete-sill')
 o['position'][0]=-1.257;o['size'][0]=.710
 # Supported paw footprint [-.86,-.677] stays outside the actual shelf edge x=-.902m, with a 4cm margin.
 assert o['position'][0]+o['size'][0]*.5<-.86
 Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(sys.argv[1],sys.argv[2])
