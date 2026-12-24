"""Bake real finite lamp visibility in a bounded sparse brick for static art; binding automatically invalidates on object, mesh, fixture, or template edits."""
from pathlib import Path
import struct,json,sys,numpy as np,tempfile,subprocess,os
from scipy.spatial.transform import Rotation
from world_shapes import shapes
def fingerprint(d):
 # Stable local content stamp, not used for security. Numeric spellings preserved by the wire parser.
 v=[d.get('objects'),d.get('templates'),d.get('meshes'),d['lights'].get('local_lights'),d['lights'].get('daylight',{}).get('strips')]
 h=0xcbf29ce484222325
 def add(s):
  nonlocal h
  for u in s.encode('utf8')+b'\xff':h=((h^u)*0x100000001b3)&0xffffffffffffffff
 def visit(v):
  if isinstance(v,dict):
   add('{')
   for k,x in v.items():add(k);visit(x)
   add('}')
  elif isinstance(v,list):
   add('[')
   for x in v:visit(x)
   add(']')
  elif isinstance(v,str):add('s');add(v)
  elif isinstance(v,bool):add('true' if v else 'false')
  elif v is None:add('null')
  else:add('n');add(json.dumps(v,allow_nan=False))
 for x in v:visit(x)
 if d.get('skin'):visit(d['skin'])
 return f'{h:016x}'
def triangles(d):
 tris=[p[ix] for _,_,p,ix,_ in shapes(d)]
 return np.concatenate(tris).astype('<f4') if tris else np.zeros((0,3,3),'<f4')
def load(d,helper,bounds):
 a,b=np.asarray(bounds[:3]),np.asarray(bounds[3:]);dims=[16,6,10];grid=np.stack(np.meshgrid(*[np.linspace(a[k],b[k],dims[k])for k in(2,1,0)],indexing='ij'),-1)[...,::-1].reshape(-1,3)
 lamps=[];samples=8
 for l in d['lights'].get('local_lights',[]):
  p=np.array(l['position']);r=min(.65,l['softness']*.32);lamps.append([p+r*np.array([np.cos(k*2.4)*np.sqrt((k+.5)/samples),.16*np.sin(k*1.1),np.sin(k*2.4)*np.sqrt((k+.5)/samples)])for k in range(samples)])
 lamps+= [None]*(4-len(lamps))
 for l in d['lights'].get('daylight',{}).get('strips',[]):
  A=np.asarray(l['a'],dtype=float);B=np.asarray(l['b'],dtype=float);L=B-A;L/=np.linalg.norm(L);N=np.cross(L,[0,1,0] if abs(L[1])<.92 else [0,0,1]);N/=np.linalg.norm(N);T=np.cross(L,N);r=min(.7,l['radius']*.68);lamps.append([A+(B-A)*(k+.5)/samples+r*np.sqrt((k+.5)/samples)*(N*np.cos(k*2.4)+T*np.sin(k*2.4))for k in range(samples)])
 lamps+=[None]*(12-len(lamps));valid=[k for k,l in enumerate(lamps)if l is not None]
 tri=triangles(d) if valid else []
 if not valid or not len(tri):
  dest=np.full((len(grid),12),255,'u1');d['lights']['direct_visibility']={'bounds':list(bounds),'binding':fingerprint(d),'transport':dest.tobytes().hex()};return {'static_triangles':0,'true_finite_segments':0,'partially_or_fully_blocked_cells_by_lamp':[]}
 rays=np.stack([np.stack([np.stack([p*np.ones_like(grid),grid],1)[:,::-1]for p in lamps[j]],axis=1)for j in valid],axis=1).astype('<f4').reshape(-1,2,3)
 with tempfile.TemporaryDirectory(prefix='aero-lamp-bake-')as tmp:
  f=Path(tmp)/'queries';ans=Path(tmp)/'results'
  with f.open('wb')as fd:fd.write(struct.pack('<2if',len(tri),len(rays),float(np.clip(.88*np.linalg.norm((b-a)/(np.array(dims)-1)),.025,1.5))));tri.tofile(fd);rays.tofile(fd)
  subprocess.run([str(helper.resolve()),str(f),str(ans)],check=True,env=dict(os.environ,OMP_NUM_THREADS='2'));r=np.frombuffer(ans.read_bytes(),'u1').reshape(len(grid),len(valid),samples).mean(-1).round().astype('u1')
 dest=np.full((len(grid),12),255,'u1');dest[:,valid]=r
 d['lights']['direct_visibility']={'bounds':list(bounds),'binding':fingerprint(d),'transport':dest.tobytes().hex()}
 return {'static_triangles':len(tri),'true_finite_segments':len(rays),'partially_or_fully_blocked_cells_by_lamp':[(j,int((dest[:,j]<250).sum()))for j in valid]}
if __name__=='__main__':
 a,b,h=map(Path,sys.argv[1:4]);bounds=list(map(float,sys.argv[4:10]));assert len(bounds)==6;d=json.loads(a.read_bytes());print(json.dumps(load(d,h,bounds)));p=json.dumps(d,separators=(',',':'),allow_nan=False).encode();assert len(p)<(2<<20)-512;b.write_bytes(p)
