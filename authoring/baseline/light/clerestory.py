"""Build removable architectural insulated glazing with swept diagonal mullions on a real barrel roof.
Imports the existing licensed project geometry_kit used by other authoring passes, never reference pixels.
"""
import math, json, sys
from pathlib import Path
def apply(doc,kit=None,yaw=60,slant=1.0,refine=True,tint=True):
 if kit is not None:sys.path.insert(0,str(kit))
 from geometry_kit import Builder,Mesh,band,add,sub,mul,unit,cross,sin,pi
 # Older prop 113 is a closed decorative dome below the new vaulted glazing.
 # It was incorrectly left in the remodeled scene as a second optical layer.
 doc['objects']=[o for o in doc['objects'] if not (o['id']=='geo-obj-113' and o.get('instance')=='geo-dome-refined-glass-glass-opal-glass')]
 a=doc['environment']['atmosphere'];a.update(sky_family='fair-weather',sky_panorama_yaw=yaw,sky_response=[.44,.055,0.0])
 names=['vaulted-principal-ribs','vaulted-laminated-glass','vaulted-clear-glass']
 if refine:
  keep={t['id']:t for t in doc['templates'] if t['id'] in {'geo-'+n for n in names}}; assert len(keep)==3
  doc['objects']=[o for o in doc['objects'] if o.get('instance') not in keep]
  doc['templates']=[t for t in doc['templates'] if t['id'] not in keep]
  doc['meshes']=[m for m in doc['meshes'] if m['id'] not in names]
  b=Builder(doc);ribs=Mesh();opal=Mesh();clear=Mesh()
  # Control stations of the existing stainless gutter. The same signed world coordinates
  # are used for newer support members so that old and new trim physically meet at the eaves.
  paths=[([(-.145,-.025),(.12,.076),(.32,.109),(.47,.151),(.553,.214)],[18,21,26,31,36]),([(.553,.214),(.64,.148),(.755,.102),(.94,.037),(1.13,-.088)],[36,32,27,20,16])]
  for idx,(co,ds) in enumerate(paths):
   p=[b.sight(*uv,z)for uv,z in zip(co,ds)]; sig=1 if idx==0 else -1
   def curve(s):
    f=s*4;i=min(3,int(f));q=f-i;p0,p1,p2,p3=p[max(0,i-1)],p[i],p[i+1],p[min(i+2,4)]
    return tuple(.5*(2*p1[j]+(-p0[j]+p2[j])*q+(2*p0[j]-5*p1[j]+4*p2[j]-p3[j])*q*q+(-p0[j]+3*p1[j]-3*p2[j]+p3[j])*q*q*q) for j in range(3))
   def point(s,t):
    # Shear the grid *within* each physical vault; no disconnection at the ridge or eaves.
    # A higher local density at the ridge comes from the rake, not a screen-space grid or texture.
    s=max(0.,min(1.,s+sig*slant*.255*t*math.sin(pi*s)))
    pp=curve(s);v=doc['camera']['eye']; ou=unit((v[0]-pp[0],0,v[2]-pp[2]))
    return add(pp,add(mul(ou,8.8*t),(0,1.*t+5.4*math.sin(t*pi*.42),0)))
   for i in range(16):
    ss=i/15;line=[point(ss,j/11)for j in range(12)]
    band(ribs,line,[(-.047,-.044),(-.054,-.013),(-.037,.029),(-.013,.05),(.035,.048),(.051,.009),(.042,-.035)],(182,199,216))
   for j in range(1,9):
    tt=j/9;band(ribs,[point(s/19,tt)for s in range(20)],[(-.023,-.023),(-.022,.029),(.03,.032),(.029,-.016)],(190,209,229))
   for ix in range(15):
    for iy in range(9):
     m=opal if (ix+iy*2)%11 in (4,9)else clear
     # Each bay has separately replaceable glass; small bevel reveals an actual deposited seam.
     for h in range(2):
      s0=(ix+(h+.004)*.5)/15;s1=(ix+(h+.996)*.5)/15
      for g in range(2):
       t0=(iy+(g+.004)*.5)/9;t1=(iy+(g+.996)*.5)/9
       v0,v1,v2,v3=[add(point(x,y),(0,.049,0))for x,y in ((s0,t0),(s1,t0),(s1,t1),(s0,t1))]
       n=unit(cross(sub(v1,v0),sub(v3,v0))); n=mul(n,-1) if n[1]>0 else n
       m.face(v0,v1,v2,v3,c=(203,224,246) if m==opal else(231,242,250),n=n)
  for name,m,mat,fin in zip(names,[ribs,opal,clear],['pearl','glass','glass'],['matte','glass','glass']):b.mesh(name,m,mat,fin);b.put(name,id='architectural-'+name)
 for t in doc['templates']:
  if t['id'] in ['geo-vaulted-clear-glass','geo-vaulted-laminated-glass']:
   t.update(finish='glass',tint_srgb=[222,237,255] if tint else [250,252,255],surface_roughness=.055)
 return doc
if __name__=='__main__':
 src,dst=sys.argv[1:3];d=json.load(open(src));arg=sys.argv[3:]
 Path(dst).write_text(json.dumps(apply(d,arg[0] if arg else None,float(arg[1]) if len(arg)>1 else 60.,float(arg[2]) if len(arg)>2 else 1.0),separators=(',',':')))
