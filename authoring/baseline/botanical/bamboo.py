"""Photographed moso bamboo blade in a compact, map-ready living mesh.  No backdrop image or new dependencies at runtime."""
from pathlib import Path
import sys,json,zlib,hashlib
import numpy as np
from PIL import Image
ID='botanical-moso-blade'
def pack(d):return json.dumps(d,separators=(',',':'),ensure_ascii=False,allow_nan=False)
def norm(v):
 n=np.linalg.norm(v);return v/n if n>1e-8 else np.zeros_like(v)
def photo(src,out):
 im=np.asarray(Image.open(src).convert('RGB')).astype(float);assert im.shape==(4000,6000,3)
 # Narrow interior transects (preview coordinates of 4100,1520 to 5200,2500): same genuine blade from mature base to taper.
 # Coordinates deliberately exclude stem, forest, sunlit soil and overlapping neighbouring leaves.
 t=np.array([0,.12,.28,.46,.65,.81,.93,1.]); y=[463,426,390,348,301,253,220,198]
 mid=np.array([231,216,201,181,148,112,84,67]); half=np.array([1.8,5.3,8.3,9.,10.,8.,4.,1.8])
 u,v=np.meshgrid(np.linspace(-1,1,48),np.linspace(0,1,104));x=np.interp(v,t,mid)+u*np.interp(v,t,half);y=np.interp(v,t,y)
 # Use actual upstream resolution and bilinear capture, not the preview asset.
 x=4100+x*(1100/606);y=1520+y*(980/540);j=x.astype(int);k=y.astype(int);a=(x-j)[...,None];b=(y-k)[...,None];p=im[k,j]*(1-a)*(1-b)+im[k,j+1]*a*(1-b)+im[k+1,j]*(1-a)*b+im[k+1,j+1]*a*b
 # Remove low-frequency exposure gradient along photograph so the engine, not the image, lights the leaf.
 med=np.median(p[:,:,:],axis=(0,1));row=np.median(p,axis=1,keepdims=True);p=(p*.70+med*.30+(.23*med-.23*row))*np.array([1.16,1.22,1.06]);p=np.clip(np.rint(p),0,255).astype('uint8')
 atlas=np.full((128,64,3),255,'uint8');tile=np.repeat(p,1,axis=1);atlas[:104,8:56]=tile;atlas[:104,:8]=tile[:,:1];atlas[:104,56:]=tile[:,-1:];atlas[104:110]=atlas[103:104];out.mkdir(exist_ok=True,parents=True)
 dst=dict(id=ID,width=64,height=128,wrap='clamp',albedo_z=zlib.compress(atlas.tobytes(),9).hex());(out/'moso-blade.surface.json').write_text(pack(dst));Image.fromarray(atlas).resize((192,384)).save(out/'blade-sample.png')
 (out/'ATTRIBUTION.md').write_text('# Botanical material attribution\n\n“Phyllostachys edulis 01.jpg”, © Σ64 (photographed 2018-05-04), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). [Original photo and license](https://commons.wikimedia.org/wiki/File:Phyllostachys_edulis_01.jpg). No endorsement is implied. The derivative rectifies a small interior leaf transect, adjusts illumination/color, and resamples it into an editable, upper-left 64×128 texture atlas. Stem and underlying dimensions, occlusion and motion stay in the Aero Dream scene geometry. Original JPEG SHA-256: '+hashlib.sha256(src.read_bytes()).hexdigest()+'.\n')
def attach(d,atlas):
 m=next((q for q in d['meshes'] if q['id']=='green-bamboo-leaves'),None)
 if not m or m.get('surface_map'):return 0
 c=np.frombuffer(bytes.fromhex(m['v12']),dtype=np.uint8).copy().reshape(-1,12);p=c[:,:6].copy().view('<i2').astype(float)/32767;tri=np.frombuffer(bytes.fromhex(m['i16']),dtype='<u2').reshape(-1,3);parent=list(range(len(c)))
 def root(i):
  while parent[i]!=i:parent[i]=parent[parent[i]];i=parent[i]
  return i
 for a,b,k in tri:parent[root(a)]=root(b);parent[root(k)]=root(b)
 groups={}
 for i in range(len(c)):groups.setdefault(root(i),[]).append(i)
 uv=np.tile([.5,.98],(len(c),1));count=0
 for g in groups.values():
  if len(g)!=4:continue
  a,l,t,r=g
  # Existing authored topology: base, near left edge, tapered tip, near right edge. Stems use neutral corner.
  # Keep every source triangle and position. The very small change in vertex normals conveys blade curvature under moving light.
  sec=norm(p[r]-p[l]);L=norm(p[t]-p[a]);n=norm(np.cross(sec,L));orig=norm(c[g,6:9].copy().view('i1').astype(float).mean(0));n=n if np.dot(n,orig)>=0 else -n
  for v,dr in [(a,-L*.14),(l,-sec*.23),(t,L*.22),(r,sec*.20)]:
   q=norm(.60*orig+.40*n+dr);c[v,6:9]=np.rint(q*127).astype('i1').view('u1')
  # Underlying vertex tint adds a little biological variation across the cluster without multiplying two greens.
  shade=np.clip((c[a,9:12]@np.array([.21,.72,.07]))/135.,.76,1.16);shade=np.clip(189+45*shade,0,255)
  c[g,9:12]=np.uint8(shade)*np.ones((4,3),dtype='uint8')
  uv[g]=[[.50,.01],[.145,.37],[.50,102/128],[.855,.37]];count+=1
 if not count:return 0
 m['v12']=c.tobytes().hex();m['uv16']=np.rint(uv*65535).astype('<u2').tobytes().hex();m['surface_map']=ID;d.setdefault('surface_maps',[]).append(atlas);return count
def apply(asset,inp,out):
 d=json.loads(inp.read_text());r=attach(d,json.loads(asset.read_text()));assert r>0;out.parent.mkdir(parents=True,exist_ok=True);b=pack(d).encode();assert len(b)<(2<<20)-512,len(b);out.write_bytes(b);print('mapped',r,'leaves;',len(b),'scene bytes')
if __name__=='__main__':{'photo':photo,'apply':apply}[sys.argv[1]](*map(Path,sys.argv[2:]))
