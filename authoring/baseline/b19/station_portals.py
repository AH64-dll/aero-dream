"""Cast ceramic arcade with connected vaults and buttresses, designed in 3-D at sidewalk grade."""
from geom49 import *
def do(b):
 d=b.d;curve=d['environment']['atmosphere']['canal_curve'];sids={'geo-station-bow','geo-vault-branch-standard','geo-vault-eave-spines'}
 d['objects']=[o for o in d['objects']if o.get('instance')not in sids and not o['id'].startswith('roof-longitudinal-')]
 R=2.30; y0=2.19; Y=5.16;cx=.765;color=(225,232,225)
 # Smooth cast drawn along a real load path: oval base → widening capital → one unbroken transverse vault.
 def sweep(mesh,pts,refaxis,cols=color):
  rows=[]
  for i,(p,r,w) in enumerate(pts):
   tg=unit(sub(pts[min(i+1,len(pts)-1)][0],pts[max(0,i-1)][0]));b1=unit(cross(tg,refaxis));b2=unit(cross(b1,tg));row=[]
   for j in range(12):
    a=2*pi*j/12;rad=add(mul(b1,r*cos(a)),mul(b2,w*sin(a)));n=unit(add(mul(b1,cos(a)/r),mul(b2,sin(a)/w)));row.append(mesh.v(add(p,rad),n,cols))
   rows.append(row)
  for i in range(len(rows)-1):
   for j in range(12):k=(j+1)%12;mesh.quad(rows[i][j],rows[i][k],rows[i+1][k],rows[i+1][j])
 m=Mesh();path=[]
 for j in range(6):
  t=j/5;path.append(((-R,.015+(y0-.015)*t,0),.133+.09*t*t,.155+.104*t**3))
 for j in range(1,33):
  a=-pi/2+pi*j/32;path.append(((R*sin(a),y0+(Y-y0)*cos(a),0),.164+.071*(abs(sin(a))**4),.182+.094*(abs(sin(a))**5)))
 for j in range(1,6):
  t=j/5;path.append(((R,y0*(1-t)+.015*t,0),.133+.09*(1-t)**2,.155+.104*(1-t)**3))
 sweep(m,path,(0,0,1));b.mesh('ceramic-complete-portal',m,'pearl','pearlescent')
 zs=[1.9,-4.64,-12.34,-18.26,-26.7,-35.5,-43.1]
 # Nonuniform station plan: the foreground unit reaches the vending machine before the express track.
 # Original source has about four *splayed* big openings with increasing apparent bend, not repetitive hoops.
 def xaxis(z):return cx+curve*z*z
 def footx(j,side):return xaxis(zs[j])+side*R+(.172 if j==1 and side==-1 else 0)
 for j,z in enumerate(zs):
  L,Rt=footx(j,-1),footx(j,1);b.put('ceramic-complete-portal',((L+Rt)*.5,0,z),((Rt-L)/(2*R),1,1),math.atan(curve*2*z)*.17,id='cast-station-portal-'+str(j))
 # One reusable cast silhouette per longitudinal span, aligned to the actual offset of every footing.
 lon=Mesh();path=[]
 for k in range(23):
  t=k/22;ang=pi*t;z=3*cos(ang);y=1.88+3.61*sin(ang);J=min(1.,sin(ang)*4.8);J=J*J*(3-2*J);rr=(.093+(.160+.066*abs(cos(ang))**5-.093)*J);w=(.106+(.165+.096*abs(cos(ang))**4-.106)*J);path.append(((0,y,z),rr,w))
 sweep(lon,path,(1,0,0));b.mesh('cast-station-longitudinal',lon,'pearl','pearlescent')
 for side in [-1,1]:
  for j,(za,zb)in enumerate(zip(zs,zs[1:])):
   xa=footx(j,side);xb=footx(j+1,side);dlen=math.hypot(xa-xb,za-zb);phi=math.atan2(xa-xb,za-zb);b.put('cast-station-longitudinal',((xa+xb)*.5,0,(za+zb)*.5),(1,1,dlen/6),phi,id='station-return-%d-%02d'%(side,j))
 # Get original true glass off the old flat rail. It still has its original albedo/coat, UV data, alpha
 # and clip. A later shading overlay can still bind its original ID.
 ids={'station-clear-canopy','station-glazing-bars','station-trainside-solar-glass'}
 for m in d['meshes']:
  name=m['id']
  if name not in ids:continue
  o=next(o for o in d['objects']if o.get('instance')=='geo-'+name);P=o['position'];S=o['size'];W=[];V=list(struct.iter_unpack('<3h3b3B',bytes.fromhex(m['v12'])));scale=1.162;ys=1.22
  for v in V:
   x,y,z=[P[k]+S[k]*v[k]/65534 for k in range(3)];axis=.745+curve*z*z;nx,ny,nz=unit(tuple(v[k+3]/S[k]for k in range(3)))
   W.append(((cx+(x-axis)*scale+curve*z*z,3.54+ys*(y-3.13),z),unit((nx/scale,ny/ys,nz-(1-scale)*2*curve*z*nx/scale))))
  low=[min(p[k]for p,n in W)for k in range(3)];hi=[max(p[k]for p,n in W)for k in range(3)];cent=mix(low,hi,.5);r=max(sub(hi,low))*.5;ix=[k[0]for k in struct.iter_unpack('<H',bytes.fromhex(m['i16']))];m.update(pack_norm_mesh(name,[mul(sub(p,cent),1/r)for p,n in W],[n for p,n in W],[v[6:9]for v in V],ix));o['position']=rounded(cent);o['size']=[2*r]*3
 # A paired footing isn't dropped on the train, koi, or service lane. Trim retired templates and meshes.
 used={o.get('instance')for o in d['objects']};d['templates']=[t for t in d['templates']if t['id']in used];tm={t['id']:t.get('mesh')for t in d['templates']};active={tm.get(o.get('instance'),o.get('mesh'))for o in d['objects']};d['meshes']=[m for m in d['meshes']if 'custom:'+m['id']in active]
def apply(src,out):
 d=json.load(open(src));b=Builder(d);b.n=36000;do(b);Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
