"""Rebind 01.walk's station collision to the same B17 analytic bend. Call once on original B16 walk file only.
Use the final scene hash after material/light/actor integration, not an intermediate hash. Other scenes unchanged."""
import hashlib,json,sys
from pathlib import Path
from geom49 import bend
old,newscene,out=map(Path,sys.argv[1:4]);new=[];sha=hashlib.sha256(json.dumps(json.loads(newscene.read_bytes()),separators=(',',':'),allow_nan=False).encode()).hexdigest()
for l in old.read_text().splitlines():
 t=l.split()
 if not t:continue
 if t[0]=='scene':t[1]=sha
 if t[0]=='floor':
  for a in [1,4,7]:t[a]=f'{float(t[a])+bend(float(t[a+2])):.7f}'
 if t[0]=='wall':
  for a in [1,3]:t[a]=f'{float(t[a])+bend(float(t[a+1])):.7f}'
 if t[0]=='spawn':t[2]=f'{float(t[2])+bend(float(t[4])):.7f}'
 new.append(' '.join(t))
out.write_text('\n'.join(new)+'\n')
