"""Apply the T8 photographed shelter oak, preserving the input's shelf, town, bench,
R13 crown and every unrelated field. No reference pixels, shadow impostors or
extra lights. Requires an R13-mapped coastal scene. Use generated walk bindings."""
from pathlib import Path
import argparse,hashlib,json,re,sys,copy
def apply(src,out,lightbake=None):
 here=Path(__file__).resolve().parent;a=json.loads((here/'trail-oak.asset.json').read_bytes());raw=src.read_bytes();d=json.loads(raw);strict=hashlib.sha256(raw).hexdigest()==a['base_sha256']
 def geo_hash(m):
  raw=bytes.fromhex(m['v12']);return hashlib.sha256(b''.join(raw[i:i+6] for i in range(0,len(raw),12))+bytes.fromhex(m['i16'])).hexdigest()
 assert all(geo_hash(m)==a['ground_signatures'][m['id']] for m in d['meshes'] if m['id']in a['ground_signatures']),'ground reshaped: refit windbreak roots before using this tool'
 ids={i['id'] for i in d['templates']};needed={o['instance']for o in a['objects']if o['instance']!='trail-oak-tree'};assert needed<=ids,'requires botanical scan crown templates'
 # The root was modeled on this headland. An unrelated custom mesh with the same name must not be accidentally stamped.
 tm={t['id']:t for t in d['templates']};assert any(m['id']=='earthen-walk-surface'for m in d['meshes']); assert any(o.get('id')=='trail-shelter-oak'for o in a['objects'])
 for k in ('meshes','templates','objects'):
  ids={i['id']for i in d[k]}; assert not ids.intersection(q['id']for q in a[k]),'already applied '+k;d[k].extend(copy.deepcopy(a[k]))
 if strict:
  for m in d['meshes']:
   if m['id']in a['sky8']:m['sky8']=a['sky8'][m['id']]
 else:
  if not lightbake:raise ValueError('source differs; supply --lightbake with current engine tools/lightbake to rebake against actual geometry')
  sys.path.insert(0,str(lightbake.resolve()));from bake import bake
  helper=(lightbake/'sky_visibility').resolve();sel=re.compile('^(headland-path|earthen-walk-surface)$')
  print(bake(d,helper,160,sel,4.),flush=True)
 for t in d['templates']:
  if t.get('mesh')=='custom:earthen-walk-surface':t['tint_srgb']=a['tint_srgb']
 z=json.dumps(d,ensure_ascii=False,separators=(',',':'),allow_nan=False).encode()
 assert len(z)<=2097152 and len(d['objects'])<=1024 and len(d['meshes'])<=64
 nv=sum(len(m.get('v12',''))//24+len(m.get('positions',[]))for m in d['meshes']);ni=sum(len(m.get('i16',''))//4+len(m.get('indices',[]))for m in d['meshes']);assert nv<=38000 and ni<=120000
 checksum=hashlib.sha256(z).hexdigest();assert not strict or checksum==a['final_sha256'];out.parent.mkdir(parents=True,exist_ok=True);out.write_bytes(z);print(checksum,len(z),len(d['objects']),nv,ni)
if __name__=='__main__':
 p=argparse.ArgumentParser(description=__doc__);p.add_argument('src',type=Path);p.add_argument('out',type=Path);p.add_argument('--lightbake',type=Path);o=p.parse_args();apply(o.src,o.out,o.lightbake)
