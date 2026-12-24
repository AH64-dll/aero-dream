"""Bake short-range *geometric* environment visibility in editable packed meshes, bounded deterministic no reference imagery.
The renderer consumes sky8 independently of light intensity, surface maps and sun shadow maps.
Usage: python bake.py input.json output.json --helper ./sky_visibility --rays 48
Objects sharing mesh vertices may sit under different buildings; intentionally never bake a common map for these receivers.
"""
from pathlib import Path
import argparse,json,numpy as np,struct,tempfile,subprocess,re,os
from scipy.spatial.transform import Rotation
from world_shapes import expand,object_data,shapes
def bake(d,helper,rays,selected,ro):
 m={x['id']:x for x in d.get('meshes',[]) if 'v12'in x};obj=object_data(d);freq={};tri=[];req=[];rec=[]
 for o in obj:freq.setdefault(o.get('mesh',''),[]).append(o)
 for o,tag,pp,idx,norm in shapes(d):
  mesh=o.get('mesh','');tri.append(pp[idx])
  if tag not in m or norm is None or len(freq[mesh])!=1 or o.get('finish') in ('wind-blades','foliage') or not selected.search(tag) or ('uv16' in m[tag] and 'surface_map' not in m[tag]):continue
  norm/=np.maximum(1e-10,np.linalg.norm(norm,axis=1))[:,None]
  radius=min(11.,max(1.35,ro*(np.percentile(np.ptp(pp,axis=0),75)**.50)));bias=min(.05,max(.0025,radius*.00165))
  req.append(np.column_stack((pp,norm,np.full(len(pp),radius),np.full(len(pp),bias))))
  rec.append((m[tag],len(pp)))
 if not req:return {}
 triangles=np.concatenate(tri).astype('<f4');points=np.concatenate(req).astype('<f4');assert len(points)<100001 and len(triangles)<4000000
 with tempfile.TemporaryDirectory(prefix='aero-skybake-')as folder:
  a,b=Path(folder)/'world',Path(folder)/'visibility'
  with a.open('wb')as f:f.write(struct.pack('<3i',len(triangles),len(points),rays));triangles.tofile(f);points.tofile(f)
  subprocess.run([str(helper),str(a),str(b)],check=True,env=dict(os.environ,OMP_NUM_THREADS='2'));result=np.frombuffer(b.read_bytes(),'u1');assert len(result)==len(points)
 offset=0;stats={}
 for x,nn in rec:
  sk=result[offset:offset+nn].copy();offset+=nn
  if 'sky8' in x:sk=np.minimum(sk,np.frombuffer(bytes.fromhex(x['sky8']),'u1'))
  x['sky8']=sk.tobytes().hex();stats[x['id']]=[int(v)for v in np.percentile(sk,[10,50,90])]
 return {'triangles':len(triangles),'receivers':len(points),'rays':len(points)*rays,'open255_percentiles':stats}
if __name__=='__main__':
 ap=argparse.ArgumentParser(description=__doc__);ap.add_argument('src',type=Path);ap.add_argument('out',type=Path);ap.add_argument('--helper',type=Path,required=True);ap.add_argument('--rays',type=int,default=48,choices=range(8,193),metavar='8..192');ap.add_argument('--select',default='.*');ap.add_argument('--radius',default=1.35,type=float);args=ap.parse_args();d=json.loads(args.src.read_bytes());stats=bake(d,args.helper.resolve(),args.rays,re.compile(args.select),args.radius);data=json.dumps(d,separators=(',',':')).encode();assert len(data)<(2<<20)-512;args.out.write_bytes(data);print(json.dumps(stats))
