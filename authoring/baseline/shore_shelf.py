"""Authored near shelf computed from the actual world's above-water island triangles.
A bounded 3-D triangular bed gives real depth to refraction, shadows and attenuation.
"""
from geometry_kit import *
from PIL import Image,ImageDraw
from scipy.ndimage import distance_transform_edt
from pathlib import Path
import numpy as np,json,sys
def apply(d):
 a=d['environment']['atmosphere'];a['water_spectrum']='shelf-lagoon'
 bounds=a['canal_bounds'];x0,z0,x1,z1,sea=bounds;res=240
 p0=np.array((x0,z0));delta=np.array((x1-x0,z1-z0));size=(res,round(res*(z1-z0)/(x1-x0)));mask=Image.new('L',size);draw=ImageDraw.Draw(mask)
 templates={t['id']:t for t in d['templates']};meshes={m['id']:m for m in d['meshes']}
 for o in d['objects']:
  name=templates.get(o.get('instance'),{}).get('mesh','')
  if not name.startswith('custom:strait-landmass-'):continue
  m=meshes[name[7:]];pos=np.array([list(q[:3])for q in struct.iter_unpack('<3h3b3B',bytes.fromhex(m['v12']))],float)/65534.;pos*=o['size'];q=o['rotation'];ang=2*math.atan2(q[1],q[3]);xx=cos(ang)*pos[:,0]+sin(ang)*pos[:,2];zz=-sin(ang)*pos[:,0]+cos(ang)*pos[:,2];pos[:,0]=xx;pos[:,2]=zz;pos+=o['position']
  coords=(pos[:,[0,2]]-p0)/delta*np.array(size)
  for three in np.frombuffer(bytes.fromhex(m['i16']),'<u2').reshape(-1,3):
   if pos[three,1].max()>sea+.10:draw.polygon([tuple(q) for q in coords[three]],fill=255)
 dist=distance_transform_edt(np.array(mask)==0,sampling=((z1-z0)/size[1],(x1-x0)/size[0]))
 # Finite sand shelf; broad flats, then slightly deeper cyan channel. Dunes are sub-metre,
 # lower than the near water, anchored in metres, and double-sided silhouettes remain editable.
 m=Mesh()
 def fn(u,v):
  x=x0+u*(x1-x0);z=z0+v*(z1-z0);D=float(dist[min(size[1]-1,max(0,round(v*(size[1]-1)))),min(size[0]-1,max(0,round(u*(size[0]-1))))]);drift=.5+.5*sin(.17*x+.24*z+.75*cos(.08*z))
  dep=.39+.087*min(70.,D)+.24*drift+.14*sin(.54*x+.2*z)
  shoal=.5+.5*sin(.14*x+.06*z+1.21*cos(.23*z))
  return (x,sea-dep,z),mix((162,163,119),(221,216,171),.24+.69*shoal)
 m.surface(fn,69,39);asset,c,r=m.asset('film-curved-basin');m0=next(i for i,x in enumerate(d['meshes'])if x['id']=='film-curved-basin');d['meshes'][m0]=asset
 o=next(x for x in d['objects']if x.get('mesh')=='custom:film-curved-basin');o.update(position=rounded(c),size=rounded([2*r]*3));return d
if __name__=='__main__':
 a,out=map(Path,sys.argv[1:3]);out.write_text(json.dumps(apply(json.loads(a.read_bytes())),separators=(',',':')))
