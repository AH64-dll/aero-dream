"""Reframe the atrium's *solid* timber-and-shoji-volume, leave optical crown height, camera and navigation fixed."""
from geom49 import *
import numpy as np
def ground_triangles(d,instance):
 o=next(o for o in d['objects']if o['id']==instance);temp=next(t for t in d['templates']if t['id']==o['instance']);m=next(m for m in d['meshes']if 'custom:'+m['id']==temp['mesh'])
 R=2*math.atan2(o['rotation'][1],o['rotation'][3]);W=np.array([v[:3]for v in struct.iter_unpack('<3h3b3B',bytes.fromhex(m['v12']))])*np.array(o['size'])/65534
 X=W[:,0]*cos(R)+W[:,2]*sin(R);Z=-W[:,0]*sin(R)+W[:,2]*cos(R);W[:,0]=X;W[:,2]=Z;W+=np.array(o['position']);T=W[np.frombuffer(bytes.fromhex(m['i16']),dtype='<u2').reshape(-1,3)];return T
def hit(b,T,u,v):
 O,V=b.ray(u,v);O=np.array(O);V=np.array(V);a=T[:,0];e1=T[:,1]-a;e2=T[:,2]-a;H=np.cross(V,e2);det=(H*e1).sum(1);inv=np.where(abs(det)>1e-8,1/(det+1e-19),0);dd=O-a;uv=(H*dd).sum(1)*inv;q=np.cross(dd,e1);vv=(q*V).sum(1)*inv;dist=(q*e2).sum(1)*inv
 cand=dist[(uv>=0)&(vv>=0)&(uv+vv<=1)&(dist>0)&(abs(det)>1e-8)]
 if len(cand):return tuple(O+V*np.min(cand))
def do(b):
 d=b.d; select(b,{'geo-furnished-teahouse','geo-pod-interior'});cx,cz=-5.888493,-11.093835
 # Lift the transom by ~0.86m without raising the crown/top silhouette or floating its lower skirt.
 # Outer skin and seam curves transform together, but printed catalog textures never enter the model.
 lo,yh,top=.56,2.456,6.080; nh=3.312
 def remap(y):return lo+(y-lo)*(nh-lo)/(yh-lo) if y<yh else nh+(y-yh)*(top-nh)/(top-yh)
 for inst in ['glass-sapphire-outer','geo-sapphire-sides','glass-sapphire-skirt','geo-pod-shell-seams']:
  o=next(o for o in d['objects']if o.get('instance')==inst);t=next(t for t in d['templates']if t['id']==inst);m=next(m for m in d['meshes']if 'custom:'+m['id']==t['mesh'])
  if inst!='geo-pod-shell-seams':
   s=(top-nh)/(top-yh) if 'outer' in inst else (nh-lo)/(yh-lo);fixed=top if 'outer'in inst else lo;o['position'][1]=fixed+(o['position'][1]-fixed)*s;o['size'][1]*=s
  else:
   # Geometric seams survive across the height hinge without stretching the cap beyond its glass.
   raw=bytearray.fromhex(m['v12']);yy=o['position'][1];sy=o['size'][1];oq=[struct.unpack_from('<h',raw,j+2)[0]for j in range(0,len(raw),12)];yw=[remap(yy+sy*q/65534)for q in oq];nc=(min(yw)+max(yw))/2;ns=max(yw)-min(yw)
   for j,(y0,y1)in enumerate(zip(oq,yw)):
    struct.pack_into('<h',raw,j*12+2,round(clamp((y1-nc)*65534/ns,-32767,32767)));n=list(struct.unpack_from('<3b',raw,j*12+6));s=(nh-lo)/(yh-lo)if yy+sy*y0/65534<yh else(top-nh)/(top-yh);n[1]=n[1]*ns/(sy*s);struct.pack_into('<3b',raw,j*12+6,*(round(v*127)for v in unit(n)))
   m['v12']=raw.hex();o['position'][1]=nc;o['size'][1]=ns
 # This raised rear wall and its right return have actual thickness. The near left sliding panel is 
 # dark & opaque while the paper backwall remains lit; no facade billboard or pre-rendered room.
 paper=Mesh();wood=Mesh();fine=Mesh();furn=Mesh();th=.752
 def world(x,y,z):return(cx+x*cos(th)+z*sin(th),y,cz-x*sin(th)+z*cos(th))
 def face(m,*p,c):m.face(*(world(*q)for q in p),c=c)
 def box(m,x0,x1,y0,y1,z0,z1,c):
  pts=[world(x,y,z)for z in (z0,z1)for y in (y0,y1)for x in (x0,x1)]
  for ix in [(0,2,3,1),(4,5,7,6),(0,4,6,2),(1,3,7,5),(2,6,7,3),(0,1,5,4)]:m.face(*(pts[i]for i in ix),c=c)
 W0,W1=-2.63,2.52;Z0,Z1=-1.41,1.67;low=.69;hi=3.21
 # Opaque ceiling soffit and timber frame: reveal reads as an interior instead of a glowing blue aquarium.
 box(wood,-3.45,2.61,hi-.075,hi+.12,-1.48,1.72,(73,81,69))
 box(wood,W0-.08,W1+.07,low,low+.31,Z0-.08,Z0+.105,(67,77,60))
 box(wood,W1-.09,W1+.075,low,low+.30,Z0,Z1,(67,77,59))
 for x in [W0,W1]:box(wood,x-.047,x+.047,low,hi,Z0-.06,Z0+.09,(68,80,69))
 # Fine shoji paper squares are genuinely arranged panels with warm variation and fine timber between.
 for j in range(15):
  for k in range(4):
   x0=W0+(W1-W0)*j/15;x1=x0+(W1-W0)/15;y0=.997+(hi-.997)*k/4;y1=y0+(hi-.997)/4
   shade=.90+.055*cos(j/14*pi-.37)+.035*k/3
   face(paper,(x0,y0,Z0+.021),(x1,y0,Z0+.021),(x1,y1,Z0+.021),(x0,y1,Z0+.021),c=mul((241,232,202),shade))
 for j in range(1,15):
  x=W0+(W1-W0)*j/15;thick=.021 if j%5 else .049
  face(fine,(x-thick,.998,Z0+.042),(x+thick,.998,Z0+.042),(x+thick,hi,Z0+.042),(x-thick,hi,Z0+.042),c=(143,144,112) if j%5 else(92,100,81))
 for k in range(1,4):
  y=.997+(hi-.997)*k/4;face(fine,(W0,y-.014,Z0+.045),(W1,y-.014,Z0+.045),(W1,y+.014,Z0+.045),(W0,y+.014,Z0+.045),c=(158,153,124))
 for j in range(6):
  z=Z0+(Z1-Z0)*j/6;z1=z+(Z1-Z0)/6;face(paper,(W1-.021,.995,z),(W1-.021,.995,z1),(W1-.021,hi,z1),(W1-.021,hi,z),c=mul((217,208,177),.78+.045*(j%3)));box(fine,W1-.053,W1-.023,.99,hi,z-.014,z+.014,(122,129,103))
 for y in [1.545,2.10,2.65]:face(fine,(W1-.050,y-.011,Z0),(W1-.050,y-.011,Z1),(W1-.050,y+.011,Z1),(W1-.050,y+.011,Z0),c=(142,143,118))
 # Actual sliding door receded into its left jamb. Front and threshold are asymmetric like the reference.
 box(wood,-3.44,-2.64,low,hi,1.43,1.65,(56,76,68))
 for x in [-3.44,-3.235,-2.66]:box(wood,x-.040,x+.040,low,hi,1.63,1.71,(51,66,60))
 box(wood,2.49,2.61,low,hi,1.55,1.70,(66,80,66))
 # Four real tatami panels with single-piece dark woven bindings, low stained table and indigo cushions.
 for j in range(2):
  for k in range(2):
   x0=-2.65+j*2.575;z0=-1.43+k*1.71
   box(furn,x0+.012,x0+2.56,.62,.71,z0+.012,z0+1.69,[(175,179,120),(187,184,129),(166,174,115),(188,188,132)][j*2+k])
   face(fine,(x0,.716,z0+.01),(x0+.04,.716,z0+.01),(x0+.04,.716,z0+1.68),(x0,.716,z0+1.68),c=(102,120,79))
 box(furn,-1.04,1.08,1.06,1.205,-.32,.67,(56,64,59))
 for x in [-.79,.79]:
  for z in [-.15,.51]:box(furn,x-.07,x+.07,.70,1.08,z-.064,z+.064,(48,54,49))
 for x in [-1.26,1.31]:box(furn,x-.31,x+.31,.713,.776,-.08,.42,(75,77,101))
 for n,m in [('shoji-paper',paper),('teahouse-timber',wood),('shoji-lattice',fine),('tatami-and-chabudai',furn)]:install(b,n,m)
 # Reveal the rounded left lawn tongue and the four pale pads instead of hiding them under a hedge.
 ob={o['id']:o for o in d['objects']}
 T=ground_triangles(d,'geo-obj-127')
 targets=[(.012,.739),(.045,.768),(.060,.804),(.048,.851)]
 for i,(u,v)in enumerate(targets):
  p=hit(b,T,u,v)
  if not p:p=b.floor(u,v,.408)
  o=ob['geo-obj-'+str(129+i)];o['position']=rounded(add(p,(0,.026,0)));o['size']=[.46+i*.014,.048,.30+i*.009];o['rotation']=yaw(-.53+.23*i)
 for o in d['objects']:
  u,v,_=projected(b,o['position']);name=o.get('instance','')
  if name in ('geo-wetland-sedge','geo-waterworn-moss-stone','geo-flower-islets') and ((u<.217 and v>.690) or (u>.847 and v>.795)):
   o['size']=[o['size'][0]*.55,o['size'][1]*.24,o['size'][2]*.55]
   o['position'][1]=max(.14,min(.31,o['position'][1]-.13))
 # Don't pay mesh budget for the two removed interiors; the net shop/capsule stays within B16 caps.
 used={o.get('instance')for o in d['objects']};d['templates']=[t for t in d['templates']if t['id']in used];tm={t['id']:t.get('mesh')for t in d['templates']};active={tm.get(o.get('instance'),o.get('mesh')) for o in d['objects']};d['meshes']=[m for m in d['meshes']if 'custom:'+m['id']in active]
def apply(src,out):
 d=json.loads(Path(src).read_bytes());b=Builder(d);b.n=32000;do(b);Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(sys.argv[1],sys.argv[2])
