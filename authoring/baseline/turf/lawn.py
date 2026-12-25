"""A retained-topology, licensed mown-lawn surface for the two station bank/walk templates. No new data paths at runtime."""
import numpy as np, zlib, sys, json, hashlib, struct
from pathlib import Path
from PIL import Image
MAP='canal-mown-lawn'
def pack(d):return json.dumps(d,separators=(',',':'),ensure_ascii=False,allow_nan=False)
def chan(a): return zlib.compress(np.asarray(np.clip(np.rint(a),0,255),dtype=np.uint8).tobytes(),9).hex()
def prepare(src,dst):
 dst.mkdir(parents=True,exist_ok=True)
 sha=hashlib.sha256(src.read_bytes()).hexdigest();assert sha=='bfd84681e4b89ceab7ab55ef64400c0a1a21a383e1745508cea2860424af2f24';raw=Image.open(src).convert('RGB');depth=128;C=np.asarray(raw.resize((depth,depth),Image.Resampling.LANCZOS),dtype=float)
 # Preserve the original vein/blade dimensions and color. Rebalance the photographic mean
 # for the engine's multiplying material and place the exposure broadly, without synthetic noise.
 mu=np.mean(C,axis=(0,1));C=(C-mu)*1.21 + np.array([145.,178.,118.]);Y=C@np.array([.22,.63,.15]);ry=(np.roll(Y,-1,0)-np.roll(Y,1,0))*.0035;rx=(np.roll(Y,-1,1)-np.roll(Y,1,1))*.0035;N=np.stack([-rx,ry,np.ones_like(Y)],axis=-1);N/=np.linalg.norm(N,axis=2,keepdims=True);N=np.rint((N*.5+.5)*63)*(255./63.)
 rec=dict(id=MAP,width=depth,height=depth,wrap='repeat',albedo_z=chan(C),normal_z=chan(N));(dst/'lawn.surface.json').write_text(pack(rec));(dst/'ATTRIBUTION.md').write_text('Mowed lawn photographed 25 June 2020 by Sisters.seamless; released CC0 1.0. [Original photographic source and license](https://commons.wikimedia.org/wiki/File:Lush_green_seamless_healthy_lawn_grass_turf_garden_mowed_texture.jpg). Image SHA256 '+sha+'. Cropped/resampled and calibrated into 128×128 repeatable photographic albedo; the accompanying restrained, six-bit-per-channel slope map is inferred from the image, not a measured photogrammetric normal field. Site license: https://creativecommons.org/publicdomain/zero/1.0/.\n')
def unitbox(name,tile):
 faces=[[6,2,7,3,7,2],[0,4,5,5,1,0],[4,0,6,2,6,0],[1,5,7,7,3,1],[4,6,7,7,5,4],[2,0,3,1,3,0]]
 normals=[(0,1,0),(0,-1,0),(0,0,-1),(0,0,1),(1,0,0),(-1,0,0)]
 V=[];U=[];I=[]
 for ff,(f,n) in enumerate(zip(faces,normals)):
  use={};axes=((0,2),(0,2),(0,1),(0,1),(2,1),(2,1))[ff]
  for i in f:
   if i not in use:
    k=len(V);use[i]=k;p=[1 if i&x else -1 for x in (4,2,1)];v=struct.pack('<hhhbbbBBB',*[32767*x for x in p],*[127*x for x in n],255,255,255);V.append(v);U.append(struct.pack('<HH',*[65535 if p[ax]>0 else 0 for ax in axes]))
   I.append(use[i])
 return dict(id=name,v12=b''.join(V).hex(),i16=struct.pack('<'+'H'*len(I),*I).hex(),uv16=b''.join(U).hex(),surface_map=MAP,uv_scale=tile)
def apply(lib,source,dest):
 d=json.loads(source.read_bytes()); assert all(m['id']!=MAP for m in d.get('surface_maps',[]));d.setdefault('surface_maps',[]).append(json.loads((lib/'lawn.surface.json').read_bytes()))
 by={t['id']:t for t in d['templates']}
 for name,tname,tile,col in [('turf-wide-bank','lawn-box-grass',[12.,2.],[176,236,127]),('turf-walk','grass-box-grass',[1.,2.],[182,239,137])]:
  t=by[tname];assert t['mesh']=='box';d['meshes'].append(unitbox(name,tile));t['mesh']='custom:'+name;t['tint_srgb']=col;t['surface_roughness']=.94
 b=pack(d).encode();assert len(d['surface_maps'])<=8 and len(d['meshes'])<=64;nv=sum(len(m.get('v12',''))//24+len(m.get('positions',[])) for m in d['meshes']);ni=sum(len(m.get('i16',''))//4+len(m.get('indices',[]))for m in d['meshes']);assert nv<=38000 and ni<=120000 and len(b)<=2**21-60000,(len(b),nv,ni)
 dest.parent.mkdir(exist_ok=True,parents=True);dest.write_bytes(b);print('wire',len(b),'spare',2**21-len(b),'vertices',nv,'indices',ni)
if __name__=='__main__':{'prepare':prepare,'apply':apply}[sys.argv[1]](*map(Path,sys.argv[2:]))
