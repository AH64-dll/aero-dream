import json,sys
from pathlib import Path
p=Path(sys.argv[0]).parent;sys.path[:0]=[str(p),sys.argv[3]];import actors as A
from swimfit import fit
d=json.loads(Path(sys.argv[1]).read_bytes());ret=fit(d,A);Path(sys.argv[2]).write_text(json.dumps(d,separators=(',',':')));print(json.dumps(ret,indent=2))
