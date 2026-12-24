"""A folded broadleaf deciduous crown, a deterministic replacement for solid spheroid foliage.
No sky plates, textures, external assets or baked camera/light direction are used.
"""
from geometry_kit import *
import json,sys
from pathlib import Path
def crown():
 m=Mesh();R=random.Random(77721)
 # Overlapping, scalloped leaf clusters on tangent planes. Open interstices between clusters allow
 # real sky/sun transmission; the crown has no enclosing ellipsoid with all pixels filled in.
 for j in range(38):
  a=j*2.39996;h=-.86+1.77*((j+.5)/38);sx=math.sqrt(1-h*h);N=unit((sx*cos(a),h,sx*sin(a)))
  rad=R.uniform(.48,.71);P=(N[0]*rad,N[1]*rad*.76,N[2]*rad);dark=R.choice([(42,98,64),(52,108,51),(67,118,52),(71,127,50),(85,139,53),(62,118,66)])
  base=mul(dark,.67+.41*(h*.5+.5)+R.uniform(-.07,.08));X=unit(cross(N,(0,1,0)));Y=unit(cross(X,N))
  # Three unequal divided leaf shingles, oriented around the spray, with serrated silhouette and distinct faces.
  for k in range(3):
   ang=R.uniform(0,pi*2);U=unit(add(mul(X,cos(ang)),mul(Y,sin(ang))));V=unit(cross(U,N));O=add(P,add(mul(N,R.uniform(-.068,.073)),mul(U,R.uniform(-.08,.09))))
   L=R.uniform(.16,.25);W=L*R.uniform(.50,.84);tilt=R.uniform(-.16,.14);col=mul(base,R.uniform(.79,1.18))
   L0=m.v(sub(O,mul(U,L)),unit(add(N,mul(V,-.3))),mul(col,.67));last=None
   for z in range(1,8):
    t=z/8;zz=(2*t-1)*L;vv=sin(t*pi)**.61;wd=W*vv*(.68 if z%2 else 1.01)
    q=add(add(O,mul(U,zz)),mul(N,.038*vv+.055*sin(t*3.3+tilt)));offset=mul(V,wd);norm=unit(add(mul(N,.69),(0,.30,0)))
    v=[m.v(add(sub(q,offset),mul(N,-.021+tilt*.13*vv)),unit(sub(norm,mul(V,.31))),mul(col,.76+R.uniform(-.05,.16))),
       m.v(add(q,mul(N,.035)),norm,mul(col,.87+t*.24)),
       m.v(add(add(q,offset),mul(N,-.04*vv)),unit(add(norm,mul(V,.43))),mul(col,.91+R.uniform(-.06,.22)))]
    if last:m.quad(last[0],v[0],v[1],last[1]);m.quad(last[1],v[1],v[2],last[2])
    else:m.ix+= [L0,v[0],v[1],L0,v[1],v[2]]
    last=v
   tip=m.v(add(add(O,mul(U,L)),mul(N,-.018)),N,mul(col,1.14));m.ix +=[last[0],tip,last[1],last[1],tip,last[2]]
  # Small individual physical leaves at edges of clusters prevent the clumpy outline from reading as rubber.
  for z in range(7):
   q=R.uniform(0,2*pi);U=unit(add(mul(X,cos(q)),mul(Y,sin(q))));V=unit(cross(U,N));p=add(P,add(mul(U,R.uniform(.13,.27)),mul(N,R.uniform(-.07,.095))));H=R.uniform(.037,.083);W=H*.50;col=mul(base,R.uniform(.78,1.29));nn=unit(add(N,(0,.19,0)))
   vs=[m.v(pt,nn,mul(col,l))for pt,l in [(sub(p,mul(U,H)),.84),(add(p,mul(V,W)),1.0),(add(p,mul(U,H)),1.19),(sub(p,mul(V,W)),.78),(add(p,mul(N,.024)),1.04)]]
   for z1 in range(4):m.ix.extend((vs[z1],vs[(z1+1)%4],vs[4]))
 return m
def author(doc):
 M=crown();mesh,c,h=M.asset('coast-leaves');idx=next(i for i,v in enumerate(doc['meshes'])if v['id']==mesh['id']);doc['meshes'][idx]=mesh
 return doc
if __name__=='__main__':
 a,fn=map(Path,sys.argv[1:3]);d=author(json.loads(a.read_bytes()));fn.parent.mkdir(parents=True,exist_ok=True);fn.write_text(json.dumps(d,separators=(',',':')))
