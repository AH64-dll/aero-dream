'''Author a true volumetric small-leaf canopy from six CC0 ambientCG LeafSet016 sampled leaf shapes and pigment.
Dependencies are offline authoring only: Pillow, numpy and scipy, plus the local LeafSet016 ZIP. The game's
renderer ships only bounded color/normal indexed geometry. No reference movie imagery, flat sky, alpha cards
or procedural color-key impostor is used. Retains tree instance transforms, sunlight opening, and wind.
'''
from geometry_kit import *
from pathlib import Path
import json,zipfile,io,sys
def profiles(zip_path):
 import numpy as np
 from PIL import Image
 from scipy import ndimage
 with zipfile.ZipFile(zip_path)as z:
  def img(k):return Image.open(io.BytesIO(z.read(next(n for n in z.namelist() if n.endswith(k+'.jpg')))))
  mask=np.asarray(img('Opacity').convert('L'))>150;rgb=np.asarray(img('Color').convert('RGB'))
  labs,n=ndimage.label(mask);labels=[i for i,c in enumerate(np.bincount(labs.ravel()))if i and c>15000]
  assert len(labels)==6,'expected original six ambientCG leaves';out=[]
  for i in labels:
   yy,xx=np.where(labs==i);ylo,yhi=yy.min(),yy.max();row=[];L=float(yhi-ylo);cy=np.percentile(yy,.8)
   for k in range(13):
    t=.015+.975*k/12;y=int(yhi-t*L);xs=np.where(labs[y]==i)[0]
    if not len(xs):y=min(yhi,max(ylo,y+2));xs=np.where(labs[y]==i)[0]
    mid=(float(xs.min())+float(xs.max()))*.5;sp=float(xs.max()-xs.min())
    cols=[]
    for q in [.13,.49,.86]:
     tx=sorted(xs,key=lambda x:abs(x-(xs.min()+q*sp)))[0];r0=np.s_[max(0,y-6):y+7,max(0,tx-6):tx+7]
     c=np.median(rgb[r0][labs[r0]==i],axis=0);cols.append(tuple(float(n)for n in c))
    row.append((t,(float(xs.min())-float(np.median(xx)))/L,(mid-float(np.median(xx)))/L,(float(xs.max())-float(np.median(xx)))/L,cols))
   out.append(row)
  return out
def mesh(data):
 M=Mesh();R=random.Random(42043)
 for st in range(16):
  a=st*2.39996;h=-.71+1.48*(st+.5)/16;rad=(1-h*h)**.5;N=unit((cos(a)*rad,h,sin(a)*rad));D=unit(add(N,(0,.24,0)));extent=R.uniform(.50,.83);P=mul(D,extent);O=mul(P,.19);M.rod(O,P,.019,.006,(64,79,43),5)
  U=unit(cross(N,(0,1,0)));S=unit(cross(N,U))
  for k in range(6):
   t=.24+.137*k;A=add(mix(O,P,t),mul(S,-.055));sg=1 if k%2 else -1
   L=R.uniform(.28,.47)*(1-.092*t);axis=unit(add(add(mul(D,R.uniform(.61,1.15)),mul(U,sg*R.uniform(.54,1.09))),mul(S,R.uniform(-.42,.57))))
   nn=unit(add(add(mul(N,.37),(R.uniform(-.23,.23),R.uniform(.49,.89),R.uniform(-.27,.27))),mul(U,R.uniform(-.54,.54))))
   lat=unit(cross(nn,axis));nn=unit(cross(axis,lat));shine=R.uniform(.68,1.21)*(.77+.25*h+.19*t)
   prev=None;rowtype=data[(st*7+k*3+R.randrange(3))%len(data)]
   for u,l,m,r,colors in rowtype:
    cc=add(A,add(mul(axis,L*u),mul(nn,L*(.12*sin(u*pi)-.14*u*u))));ar=[]
    for v,co in zip((l,m,r),colors):
     point=add(add(cc,mul(lat,v*L*1.21)),mul(nn,-abs(v)*L*.38))
     normal=unit(add(add(nn,mul(lat,-v*.73)),mul(axis,.13*(2*u-1))))
     # Scanned pigment, with the original scan's warm olive mixed with cool ambient understory.
     C=(co[0]*1.12+4,co[1]*1.19+9,co[2]*1.39+23)
     ar.append(M.v(point,normal,mul(C,shine)))
    if prev:M.quad(prev[0],ar[0],ar[1],prev[1]);M.quad(prev[1],ar[1],ar[2],prev[2])
    prev=ar
 return M
def author(doc,zip_path):
 if not any(m['id']=='coast-leaves'for m in doc['meshes']):return doc
 # Scatter four or five smaller real branching sprays around each coarse authored crown location.
 # More but physically smaller leaves; avoid both a rubber spherical solid and giant botanical specimens.
 import copy
 if any(o.get('id','').startswith('botanic-oak-') for o in doc['objects']):raise ValueError('oak already applied')
 extra=[];R=random.Random(1042)
 for j,o in enumerate(doc['objects']):
  if o.get('instance')!='geo-coast-leaves' or o['size'][0]<1.9:continue
  center=list(o['position']);size=list(o['size']);scale=.55 if j%2 else .50
  o['size']=rounded(mul(size,scale));o['position']=rounded((center[0],center[1]-.020*size[1],center[2]))
  for h in range(4):
   a=h*pi/2+2.4*j+R.uniform(-.23,.23);sc=R.uniform(.37,.52);radius=.278 if h%2 else .31
   q=copy.deepcopy(o);q['id']='botanic-oak-%d-%d'%(j,h);q['size']=rounded((size[0]*sc,size[1]*sc*R.uniform(.82,1.13),size[2]*sc))
   q['position']=rounded((center[0]+cos(a)*size[0]*radius,center[1]+size[1]*R.uniform(-.20,.19),center[2]+sin(a)*size[2]*radius))
   q['rotation']=yaw(a);extra.append(q)
 doc['objects'].extend(extra)
 # Keep the silhouettes of the outer shoots; add a darker biological core where an actual old crown occludes itself.

 # Inboard shade-tolerant layers visually and physically fill the large central perforation. They are separate
 # twigs behind the hero boughs, never an opaque ball; preserve the narrow shaft reaching the bench.
 b=Builder(doc);cam=doc['camera'];e=cam['eye'];F=unit(sub(cam['target'],e));Rt=unit(cross(F,(0,1,0)));Up=cross(Rt,F);K=math.tan(math.radians(cam['fov']*.5))
 def project(P):
  q=sub(P,e);z=dot(q,F);return .5+.5*dot(q,Rt)/z/K,.5-.5*dot(q,Up)/z/K,z
 templ=copy.deepcopy(next(t for t in doc['templates']if t['id']=='geo-coast-leaves'));templ.update(id='geo-inner-oak-leaves',tint_srgb=[151,185,156]);doc['templates'].append(templ)
 orig=[o for o in doc['objects'] if o.get('instance')=='geo-coast-leaves' and o['size'][0]>1.0]
 measured=[(o,project(o['position']))for o in orig]
 sun=(.405,-.492,.777);u=.48;v=.74;gy=5.35+.48*sin(4.2*u)+.37*cos(10.2*u+v*1.8)-.43*(v-.65);patch=b.floor(u,v,gy)
 for k in range(32):
  xx=-.06+(k%8)*.044+R.uniform(-.021,.021);yy=.137+(k//8)*.061+R.uniform(-.024,.024)-.026*cos(xx*14);closest,cam0=min(measured,key=lambda pp:(pp[1][0]-xx)**2+(pp[1][1]-yy)**2)
  P0=b.sight(xx,yy,cam0[2]+R.uniform(.26,1.03));sunpoint=add(patch,mul(sun,(P0[1]-patch[1])/sun[1]));D=math.hypot(P0[0]-sunpoint[0],P0[2]-sunpoint[2])
  ss=closest['size'];scale=R.uniform(.68,1.01)
  if D<1.25+.37*ss[0]*scale:continue
  new=copy.deepcopy(closest);new['id']='botanic-oak-interior-'+str(k);new['instance']=templ['id'];new['position']=rounded(P0);new['size']=rounded((ss[0]*scale,ss[1]*scale*.82,ss[2]*scale));new['rotation']=yaw(k*2.4);doc['objects'].append(new)
 # Finer sprays alone leave sky windows and visible black forks where the reference has a continuous shaded undercrown.
 # A separate inboard curtain is made of nested, ruffled leaf whorls (open geometry, no enclosing spheres).
 R0=random.Random(725);T=Mesh()
 for row in range(23):
  q=row*2.4;L=R0.uniform(.25,.46);D=(cos(q),.15-.48*R0.random(),sin(q));S=(-D[2],0,D[0]);O=(.36*cos(q)*sin(row*.4),.23*sin(row*5.6),.38*sin(q)*cos(row*.7));col=R0.choice([(37,83,57),(43,89,61),(40,78,53),(48,93,60),(54,97,60)])
  mid=[]
  for ix in range(8):
   t=ix/7;z=L*(2*t-1);w=.36*(.18+.82*sin(pi*t)**.39)*(.75 if ix%2 else 1)
   pp=add(O,add(mul(D,z),(0,.06*sin(ix*.86+row),0)));nn=unit((D[0]*.34,-.22+.73*R0.random(),D[2]*.34))
   ids=[T.v(add(add(pp,mul(S,c*w)),(0,-abs(c)*.09,0)),nn,mul(col,(.82+.18*R0.random())*(.99 if c else 1.22)))for c in (-1,0,1)]
   if mid:T.quad(mid[0],ids[0],ids[1],mid[1]);T.quad(mid[1],ids[1],ids[2],mid[2])
   mid=ids
 hasset,_,_=T.asset('oak-undercrown');doc['meshes'].append(hasset);doc['templates'].append(dict(id='geo-shadowed-oak-leaves',mesh='custom:oak-undercrown',material='pearl',finish='foliage'))
 for k in range(30):
  xx=-.012+.257*(k%10)/9+R0.uniform(-.019,.019);yy=.133+.071*(k//10)-.037*cos(9*xx)+R0.uniform(-.013,.021)
  near,ca=min(measured,key=lambda pp:(pp[1][0]-xx)**2+(pp[1][1]-yy)**2)
  if math.hypot(xx-ca[0],yy-ca[1]) > .084:continue
  z=ca[2]-.55+.32*R0.random();P0=b.sight(xx,yy,z);pos=add(patch,mul(sun,(P0[1]-patch[1])/sun[1]))
  if math.hypot(P0[0]-pos[0],P0[2]-pos[2])<2.45:continue
  sc=z*.133*R0.uniform(.80,1.06);O=copy.deepcopy(near);O.update(id='botanic-oak-shade-'+str(k),instance='geo-shadowed-oak-leaves',position=rounded(P0),size=rounded((sc,sc*.62,sc*.84)),rotation=yaw(k*2.399));doc['objects'].append(O)
 asset,_,_=mesh(profiles(zip_path)).asset('coast-leaves');doc['meshes'][next(i for i,m in enumerate(doc['meshes'])if m['id']=='coast-leaves')]=asset;return doc
if __name__=='__main__':
 src,dst,z=map(Path,sys.argv[1:4]);dst.parent.mkdir(parents=True,exist_ok=True);d=author(json.loads(src.read_bytes()),z);dst.write_text(json.dumps(d,separators=(',',':')))
