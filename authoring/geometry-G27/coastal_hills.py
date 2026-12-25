"""Physically sculpt distant ridges and the near right planted shoulders without touching water, view, light or tree canopy."""
from geom49 import *
from tea_room import ground_triangles
import numpy as np
def do(b):
 d=b.d;q=0;rr=random.Random(918)
 for name in ('distance-hills-0','strait-landmass-1'):
  m=next(m for m in d['meshes']if m['id']==name);o=next(o for o in d['objects']if o.get('instance')=='geo-'+name);raw=bytearray.fromhex(m['v12']);P=o['position'];S=o['size']
  for j in range(0,len(raw),12):
   v=struct.unpack_from('<3h3b3B',raw,j);x,y,z=[P[k]+v[k]*S[k]/65534 for k in range(3)]
   if name=='distance-hills-0':
    if y<-.04:continue
    # Low tidal tongue towards the channel, with an irregular succession of shoulder, saddle & high head.
    # Amplitudes are applied in metres anchored to the physical water level, not a sky lookup/image.
    rise=.33+.64*clamp((x-66)/49)+.083*cos(.165*x+.092*z)+.064*sin(.355*x-.16*z)
    y*=rise
    band=clamp(y/.64);wave=.59+.23*clamp(1+sin(.45*x+.24*z))+.17*cos(.73*z-.24*x)
    c=mix((134,148,106),mul((52,107,49),wave),band)
   else:
    u,vv,D=projected(b,(x,y,z));w=clamp((x-27.35)/12)*clamp((-z-30)/4.0)
    if w<=.003 or y<.24:continue
    y=.23+(y-.23)*(1-w*.70)+(.10*sin(.58*x+.72*z)*w);c=mix(v[6:9],(66+7*cos(.4*x),113+7*sin(.6*z),54),.70*w)
   struct.pack_into('<h',raw,j+2,round(clamp((y-P[1])/S[1]*65534,-32767,32767)));struct.pack_into('<3B',raw,j+9,*rgb(c))
  m['v12']=raw.hex()
 # Root repeated low grouped tree models on the reshaped far hill and the shoulder near the bridge.
 # Existing R13 canopy foreground never participates. Sparse small groups read as wooded contours only.
 for meshid,ns in [('distance-hills-0',14),('strait-landmass-1',7)]:
  ob=next(o for o in d['objects']if o.get('instance')=='geo-'+meshid);T=ground_triangles(d,ob['id'])
  # Guard the actual world triangles to ensure no new bush hangs beyond the physical silhouette.
  from tea_room import hit
  for i in range(250):
   u=rr.uniform(.792,1.065) if ns==14 else rr.uniform(.905,1.059);v=rr.uniform(.439,.476) if ns==14 else rr.uniform(.536,.590)
   p=hit(b,T,u,v)
   if not p or p[1]<.18:continue
   o=dict(next(o for o in d['objects']if o.get('instance')=='geo-marina-residential-gardens'));s=rr.uniform(.9,1.5) if ns==14 else rr.uniform(.65,1.16);o['size']=[v*s for v in o['size']];o['position']=[p[0],p[1]+o['size'][1]*.16,p[2]];o['rotation']=yaw(rr.random()*pi);o['id']='headland-groves-%02d'%q;q+=1;d['objects'].append(o)
   if q==(14 if ns==14 else 21):break
   if len(d['objects'])>=1023:break
def apply(src,out):
 d=json.load(open(src));do(Builder(d));Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
