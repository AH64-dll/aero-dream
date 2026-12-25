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
     C=(co[0]*.94,co[1]*1.015,co[2]*1.08+3)
     ar.append(M.v(point,normal,mul(C,shine)))
    if prev:M.quad(prev[0],ar[0],ar[1],prev[1]);M.quad(prev[1],ar[1],ar[2],prev[2])
    prev=ar
 return M
def author(doc,zip_path):
 if not any(m['id']=='coast-leaves'for m in doc['meshes']):return doc
 asset,_,_=mesh(profiles(zip_path)).asset('coast-leaves');doc['meshes'][next(i for i,m in enumerate(doc['meshes'])if m['id']=='coast-leaves')]=asset;return doc
if __name__=='__main__':
 src,dst,z=map(Path,sys.argv[1:4]);dst.parent.mkdir(parents=True,exist_ok=True);d=author(json.loads(src.read_bytes()),z);dst.write_text(json.dumps(d,separators=(',',':')))
