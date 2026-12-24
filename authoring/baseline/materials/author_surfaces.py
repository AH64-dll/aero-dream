"""Prepare offline, CC0 photo surface maps, then add them to B16+ scenes without altering authored finish/lighting/object transforms.
Usage: python author_surfaces.py prepare RAW ASSET_DIRECTORY ; python author_surfaces.py attach ASSET_DIRECTORY SCENES OUTPUT
RGB8 rows in upper-left UV convention. Only named author-created geometry is mapped; no reference-video material is used.
"""
from pathlib import Path
import argparse,json,zlib,math,struct,copy,hashlib
import numpy as np
from PIL import Image
from collections import defaultdict
TILES={
 # upstream id, credited author, size, average sRGB, relief and chroma
 'pearl-plaster':('white_plaster_02','Rob Tuytel',80,247,11,.08,.17),
 'porcelain-mineral':('marble_tiles','Charlotte Baglioni',128,250,7,.045,.12),
 'bank-aggregate':('smooth_concrete_floor','Dimitrios Savva',80,248,18,.11,.2),
 'meadow-leaf':('leafy_grass','Charlotte Baglioni',128,239,25,.22,.48),
 'path-loam':('farm_soil','Amal Kumar',128,235,26,.15,.50),
}
def packed(s):return json.dumps(s,ensure_ascii=False,allow_nan=False,separators=(',',':'))
def raw_channel(a):return zlib.compress(np.ascontiguousarray(np.clip(np.rint(a),0,255).astype('uint8')).tobytes(),9).hex()
def prepare(raw,lib):
 lib.mkdir(parents=True,exist_ok=True); licenses=[]
 for name,(source,author,n,mean,contrast,chroma,relief) in TILES.items():
  manifest=json.loads((raw/(source+'.json')).read_text()); receipt=dict(id=name,source=source,asset='https://polyhaven.com/a/'+source,author=author,license='CC0-1.0',license_url='https://polyhaven.com/license',channels={})
  maps={}
  for key in ['Diffuse','nor_gl','arm']:
   path=raw/(source+'-'+key+'.jpg');b=path.read_bytes();r=manifest[key]['1k']['jpg'];assert len(b)==r['size'] and hashlib.md5(b).hexdigest()==r['md5'],path
   pix=Image.open(path).convert('RGB').resize((n,n),Image.Resampling.LANCZOS);maps[key]=np.asarray(pix).astype('float32'); receipt['channels'][key]={'url':r['url'],'md5':r['md5'],'sha256':hashlib.sha256(b).hexdigest()}
  # B16 geometry carries its authored hue, so this *detail* albedo is near neutral. Use a robust
  # exposure for each image; unlike a procedural noise tile these chroma/vein/pore patterns stay photographic.
  color=maps['Diffuse'];Y=color@np.array([.2126,.7152,.0722]);dev=max(2.,np.std(Y));albedo=mean+(np.clip((Y-np.median(Y))/dev,-3.,2.)*contrast)[...,None]+chroma*(color-Y[...,None]-(color-Y[...,None]).mean((0,1)))
  nrm=maps['nor_gl']/127.5-1.;nrm[...,:2]*=relief;nrm/=np.maximum(1e-5,np.linalg.norm(nrm,axis=-1,keepdims=True))
  arm=maps['arm']/255.;orm=np.zeros_like(arm);orm[...,0]=.98-.22*(1.-arm[...,0]);orm[...,1]=.90+.10*arm[...,1];orm[...,2]=0
  doc=dict(id=name,width=n,height=n,wrap='repeat',albedo_z=raw_channel(albedo),normal_z=raw_channel((nrm*.5+.5)*255),orm_z=raw_channel(orm*255));(lib/(name+'.surface.json')).write_text(packed(doc));licenses.append(receipt)
 (lib/'asset-provenance.json').write_text(json.dumps(licenses,indent=2)+'\n')
def attach_mesh(m,bank,lib,kind,axis,tile):
 if 'v12' not in m or m.get('surface_map'):return False
 if kind not in bank:bank[kind]=json.loads((lib/(kind+'.surface.json')).read_text())
 b=np.frombuffer(bytes.fromhex(m['v12']),np.uint8).reshape(-1,12);pos=b[:,:6].copy().view('<i2').astype(float)/32767.;uv=pos[:,axis]*.5+.5
 m['uv16']=np.rint(np.clip(uv,0,1)*65535).astype('<u2').tobytes().hex();m['uv_scale']=[float(x)for x in tile];m['surface_map']=kind;return True
def split_path(d,m):
 # Headland-path includes both grass and a brown soil trail. Partition vertex-coloured terrain on triangle
 # edges, sharing every boundary position and normal; do not displace the playable terrain.
 idx=np.frombuffer(bytes.fromhex(m['i16']),dtype='<u2').reshape(-1,3);v=np.frombuffer(bytes.fromhex(m['v12']),np.uint8).reshape(-1,12)
 color=v[idx,9:].mean(1);soil=color[:,0]>color[:,1]-2
 if not np.any(soil) or np.all(soil) or len(d['meshes'])>=63:return
 # Predict real mesh budget after splitting before modifying. Shared seam vertices add only a narrow ring.
 n0=np.unique(idx[~soil]).size; n1=np.unique(idx[soil]).size; total=sum(len(x.get('v12',''))//24+len(x.get('positions',())) for x in d['meshes'])
 if total+n0+n1-len(v)>38000:return
 targets=[t for t in d['templates'] if t.get('mesh')=='custom:'+m['id']]; instances={t['id'] for t in targets}
 if not targets:return
 orig=dict(m);sky=bytes.fromhex(m['sky8']) if 'sky8'in m else None
 def subset(dest,tris,n):
  used,inv=np.unique(tris.reshape(-1),return_inverse=True);dest['id']=n;dest['v12']=v[used].tobytes().hex();dest['i16']=inv.astype('<u2').tobytes().hex()
  if sky is not None:dest['sky8']=bytes(sky[i]for i in used).hex()
 x={};subset(x,idx[soil],'earthen-walk-surface');subset(m,idx[~soil],m['id']);d['meshes'].append(x)
 for ix,t in enumerate(targets):
  y=dict(t,id='earthen-walk-'+str(ix),mesh='custom:earthen-walk-surface');d['templates'].append(y)
  for j,o in enumerate(list(d['objects'])):
   if o.get('instance')==t['id']:d['objects'].append(dict(o,id='earth-walk-'+str(ix)+'-'+str(j),instance=y['id']))
def attach(lib,inp,out):
 out.mkdir(parents=True,exist_ok=True);log={}
 for p in sorted(inp.glob('0?.json')):
  d=json.loads(p.read_bytes()); meshes=d.get('meshes',[]);bank={s['id']:s for s in d.get('surface_maps',[])};changed=[]
  for m in list(meshes):
   if m['id']=='headland-path' and not m.get('surface_map') and not any(x['id']=='earthen-walk-surface' for x in meshes):split_path(d,m)
  uses={'station-cast-fork':('pearl-plaster',(2,1),(2,3)), 'mossy-islet':('meadow-leaf',(0,2),(4,4)), 'waterworn-moss-stone':('bank-aggregate',(0,2),(1,1)), 'polished-porcelain':('porcelain-mineral',(0,2),(8,8)), 'planted-roof':('meadow-leaf',(0,2),(40,40)), 'headland-path':('meadow-leaf',(0,2),(60,60)), 'earthen-walk-surface':('path-loam',(0,2),(60,60)), 'seafoam-gallery-shell':('pearl-plaster',(1,2),(9,9))}
  uses.update({key:('pearl-plaster',(2,1),(2,3)) for key in ['vault-branch-standard','vault-eave-spines']})
  uses.update({key:('pearl-plaster',(0,1),(4,4))for key in ['sunroom-tiers','sunroom-caps','sunroom-crown','sunroom-foot']})
  for m in meshes:
   if m['id']in uses and attach_mesh(m,bank,lib,*uses[m['id']]):changed.append(m['id'])
  if bank:d['surface_maps']=list(bank.values())
  encoded=packed(d).encode(); assert len(encoded)<(2<<20)-512,(p,len(encoded),'scene wire budget');(out/p.name).write_bytes(encoded);log[p.name]=(len(encoded),changed)
 print(json.dumps(log,indent=2))
if __name__=='__main__':
 import sys
 task=sys.argv[1];args=list(map(Path,sys.argv[2:]));{'prepare':prepare,'attach':attach}[task](*args)
