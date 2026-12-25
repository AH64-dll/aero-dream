"""Install only actor-field deltas onto otherwise independently edited 3-D scenes.
python patch.py make BASE NEW OUTPATCH   |  python patch.py apply BASE OUTDIR OUTPATCH
Use exact byte-record weld only if combined geometry requires it. No source media needed.
"""
import sys,json,copy
from pathlib import Path
from weld import optimize
command,base,other,archive=sys.argv[1:5];base,other,archive=map(Path,[base,other,archive])
def merge(d,area,idkey,areaPatch):
 rows={x[idkey]:x for x in d.get(area,[])}
 for id,delta in areaPatch.items():
  if delta is None:rows.pop(id,None);continue
  if id not in rows:rows[id]={}
  for k,v in delta.items():
   if v is None:rows[id].pop(k,None)
   else:rows[id][k]=v
 d[area]=list(rows.values());return d
if command=='make':
 bag={}
 for f in ('01.json','03.json','04.json'):
  before,after=[json.loads((p/f).read_bytes())for p in [base,other]];areas={}
  for area,idkey in [('meshes','id'),('objects','id'),('skin','mesh'),('surface_maps','id')]:
   b={x[idkey]:x for x in before.get(area,[])};a={x[idkey]:x for x in after.get(area,[])};p={}
   for id in sorted(set(a)|set(b)):
    # Nonactor meshes might have been reordered by exact-index packing on standalone candidate.
    # The integrated scene is instead optimized against the incoming *current* architecture.
    if not (id.startswith('hero-') or (area=='meshes' and id=='woven-mat') or (area=='surface_maps' and (id.startswith('mint-') or id=='rush-woven-igusa'))):continue
    if a.get(id)==b.get(id):continue
    if id not in a:p[id]=None;continue
    if id not in b:p[id]=a[id];continue
    p[id]={k:a[id].get(k)for k in sorted(set(a[id])|set(b[id])) if a[id].get(k)!=b[id].get(k)}
   # Supersede the temporary two rigid arm chunks when applied on top of B19–29, not only pristine B16.
   if f=='01.json' and any(m['id']=='hero-stretch-forearm-2'for m in after.get('meshes',[])):
    for id in {'objects':['hero-forefinger-0','hero-forefinger-2'],'meshes':['hero-cat-glove','hero-cat-shoulder']}.get(area,[]):
     if id not in a:p[id]=None
   if p:areas[area]=[idkey,p]
  bag[f]=areas
 archive.write_text(json.dumps(bag,separators=(',',':')))
elif command=='apply':
 other.mkdir(parents=True,exist_ok=True);bag=json.loads(archive.read_bytes())
 for f,areas in bag.items():
  d=json.loads((base/f).read_bytes())
  for area,(idkey,p)in areas.items():merge(d,area,idkey,p)
  d=optimize(d);(other/f).write_text(json.dumps(d,separators=(',',':')))
else:raise SystemExit('unknown action')
