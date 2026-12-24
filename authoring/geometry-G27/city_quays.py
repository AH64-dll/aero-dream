"""Second pass over porto: keep separate garden terraces, visible vermilion landmark, pale landscaped breakwater."""
from geom49 import *
from tea_room import ground_triangles,hit
import numpy as np
def do(b):
 d=b.d;R=random.Random(6041);T0=ground_triangles(d,'geo-obj-9701');T1=ground_triangles(d,'geo-obj-9702');T=np.concatenate((T0,T1))
 def ground(u,v):return hit(b,T,u,v)
 def y_at(x,z,T):
  A=T[:,0];B=T[:,1];C=T[:,2];e1=B-A;e2=C-A;den=e1[:,0]*e2[:,2]-e1[:,2]*e2[:,0];inv=np.where(abs(den)>1e-6,1/(den+1e-20),0);V1=x-A[:,0];V2=z-A[:,2];q=(V1*e2[:,2]-V2*e2[:,0])*inv;r=(V2*e1[:,0]-V1*e1[:,2])*inv;mask=(q>=0)&(r>=0)&(q+r<=1)&(abs(den)>1e-6);ys=(A[:,1]+q*e1[:,1]+r*e2[:,1])[mask];return float(max(ys))if len(ys) else None
 def resize(o,q,w=1):
  yp=o['position'][1]-.49*o['size'][1];o['size']=[o['size'][0]*w,o['size'][1]*q,o['size'][2]*w];o['position'][1]=yp+.49*o['size'][1]
 # Keep visual openings. The reference mid-left is a sunlit garden neighborhood, not a mantle of
 # repeated towers: only two old tall shapes and two near fronts stay at full size. Real 3D materials
 # still receive the same scene sunlight and fog.
 drop={'geo-obj-324','pearl-quarter-01','pearl-quarter-02','pearl-quarter-05','pearl-quarter-07','pearl-quarter-08','pearl-quarter-09','pearl-quarter-11','pearl-quarter-13'}
 for o in d['objects']:
  n=o['id'];nm=o.get('instance','');u,v,dep=projected(b,o['position'])
  if n=='geo-obj-14205':resize(o,.43,.62)
  if n=='geo-obj-14203':resize(o,.72,.68)
  if n=='geo-obj-14204':resize(o,.78,.80)
  if n=='geo-obj-14207':resize(o,.55,.67)
  if n=='geo-obj-14211':o['instance']='geo-shore-residence-0';resize(o,.82,.76)
  if n=='geo-obj-14210':resize(o,.62,.75)
  if n in ('geo-obj-6044','geo-obj-327'):drop.add(n)
  if nm.startswith('geo-seafront-block'):
   if .215<u<.42:resize(o,R.uniform(.41,.68),.75)
   if .62<u<1.02:
    if R.random()<.53:drop.add(n)
    else:resize(o,R.uniform(.56,.83),R.uniform(.75,.94))
   if .12<u<.21 and R.random()<.46:resize(o,.68,.73)
  if nm=='geo-waterfront-villa'and .29<u<.44 and dep<65 and R.random()<.34:drop.add(n)
 d['objects']=[o for o in d['objects']if o['id']not in drop]
 # Genuine rounded three-tiered red-roof neighborhood pavilion. Roof heights vary quadratically towards
 # upturned eaves; separated glazed verandas/recessed timber levels leave shadow behind the deep returns.
 P=ground(.276,.562);M=Mesh()
 if P:
  x,y,z=P;M.box((x,y+.16,z),(4.72,.32,3.79),(220,214,181));M.box((x,y+.42,z),(4.10,.52,3.39),(224,213,181))
  for k in range(3):
   yy=y+.53+1.41*k;hw=[2.22,1.75,1.15][k];hd=hw*.79;hh=[.71,.65,.64][k]
   M.box((x,yy+hh*.43,z),(hw*1.36,hh*.86,hd*1.31),(144,102,76))
   for cx in [-.64,0,.64]:
    M.rod((x+cx*hw,yy,z+.69*hd),(x+cx*hw,yy+hh,z+.69*hd),.077,.073,(123,64,47),6)
   yb=yy+hh;ri=hw*.55
   for s in range(4):
    a=pi*(.25+.5*s);zz=pi*(.25+.5*(s+1));s1=(cos(a),sin(a));s2=(cos(zz),sin(zz))
    def q(t,v):
     a0=s1[0]+t*(s2[0]-s1[0]);b0=s1[1]+t*(s2[1]-s1[1]);rx=(1-v)*hw+v*hw*.39;rz=(1-v)*hd+v*hd*.36
     return (x+1.414*a0*rx,yb+v*.74+.22*(abs(t-.5)*2)**2.4*(1-v)-.11*sin(pi*v),z+1.414*b0*rz)
    for j in range(5):
     for l in range(2):
      M.face(q(j/5,l/2),q((j+1)/5,l/2),q((j+1)/5,(l+1)/2),q(j/5,(l+1)/2),c=[(152,61,43),(172,77,54),(148,62,50)][l])
   M.box((x,yb+.675,z),(hw*.72,.135,hd*.69),(159,78,56))
  M.rod((x,y+4.31,z),(x,y+4.69,z),.083,.025,(156,145,107),7);install(b,'vermilion-water-garden',M)
 # Shallow cream waterfront (not a dark tall retaining wall), traced in world X/Z from the real bay
 # land/water threshold. Narrower upland path ties the pavilion apron to the coast in depth.
 coast=Mesh();garden=Mesh()
 for isright,groundmesh,x0,x1,zmin,zmax in [(False,T0,-25.5,2.2,-68,-30),(True,T1,10,34,-55,-18)]:
  chain=[]
  for x in np.linspace(x0,x1,36 if not isright else 29):
   choose=None
   for z in np.linspace(zmax,zmin,85):
    y=y_at(x,z,groundmesh)
    if y is not None and y>.035:choose=(float(x),y+.10,float(z));break
   if choose and (not chain or math.dist(choose,chain[-1])<4.35):chain.append(choose)
   else:
    if len(chain)>1:band(coast,chain,[(-.29,-.45),(-.33,.03),(-.24,.11),(.23,.11),(.30,.04),(.28,-.16)],(224,223,189))
    chain=[choose]if choose else[]
  if len(chain)>1:band(coast,chain,[(-.29,-.45),(-.33,.03),(-.24,.11),(.23,.11),(.30,.04),(.28,-.16)],(224,223,189))
 for path in [[(.265,.522),(.266,.532),(.274,.546),(.296,.557),(.310,.569),(.325,.581),(.332,.591)],[(.214,.571),(.239,.567),(.268,.562),(.302,.558),(.325,.550),(.350,.539)],[(.64,.640),(.67,.651),(.697,.664),(.711,.672)]]:
  ls=[ground(u,v)for u,v in path];ls=[add(p,(0,.13,0))for p in ls if p is not None]
  if len(ls)>1:band(coast,ls,[(-.59,-.10),(-.56,.016),(.56,.022),(.60,-.092)],(238,225,199))
 install(b,'garden-promenades',coast)
 # Plant shade and lower canopy around the timber pavilion, not over it. Use groups already present,
 # and replace same number of redundant hillslope crowns to respect 1024-instance bounds.
 old=[o for o in d['objects']if o['id'].startswith('quarter-group')];sites=[(.181,.605),(.205,.593),(.222,.589),(.262,.590),(.313,.574),(.344,.558),(.366,.566),(.377,.553),(.398,.553),(.419,.547),(.286,.533),(.233,.55),(.324,.536),(.369,.536),(.62,.64),(.682,.662),(.749,.653),(.779,.664),(.870,.633),(.972,.651),(.81,.660)]
 for k,(o,(u,v))in enumerate(zip(old,sites)):
  p=ground(u,v)
  if p is None:continue
  o['position']=[p[0],p[1]+o['size'][1]*.15,p[2]];o['size']=[s*(1.20 if k<14 else 1.07)for s in o['size']]
 # This terrain-fit, raised seaside path replaces the older short disconnected rendered line.
 d['objects']=[o for o in d['objects']if o.get('instance')!='geo-terraced-paths'];d['templates']=[t for t in d['templates']if t['id']!='geo-terraced-paths'];d['meshes']=[m for m in d['meshes']if m['id']!='terraced-paths']
def apply(src,out):
 d=json.load(open(src));do(Builder(d));Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
