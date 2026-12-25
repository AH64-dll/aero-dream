"""Update the known packaged shader resource pin while iterating local builds; release must rerun its full descriptor tool."""
import sys,json,hashlib
from pathlib import Path
p=Path(sys.argv[1]);fd=p/'aero-release.json';j=json.loads(fd.read_text())
for x in j['resource_pins']:
 if x['id']=='shaders/pond-optics.frag':
  b=(p/'resources'/x['id']).read_bytes();x.update(bytes=len(b),sha256=hashlib.sha256(b).hexdigest())
for x in j['presentation']['resources']:
 if x['path']=='shaders/pond-optics.frag':x['sha256']=hashlib.sha256((p/'resources'/x['path']).read_bytes()).hexdigest()
fd.write_text(json.dumps(j,separators=(',',':')))
