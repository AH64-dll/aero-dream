"""Build one *visible when walked to* coastal shelter oak. Density, shade and dapple are real mesh silhouettes;
no in-frame shadow art, alpha shadow-only caster, light override, or reference image."""
from land import *
import struct,math
def apply(src,dest,variant=1):
 d=json.loads(Path(src).read_bytes());A=Land(d);rng=np.random.default_rng(43095);V=[];N=[];C=[];UV=[];I=[]
 def unit(p):return np.asarray(p,float)/max(1e-9,np.linalg.norm(p))
 def v(p,n,c,u):V.append(p);N.append(unit(n));C.append(np.clip(c,0,255));UV.append(u);return len(V)-1
 variant=int(variant);root=A.ground(11.7,3.05) if variant>=2 else A.ground(9.25,3.75);assert root is not None;root[1]-=.12;tree=np.array([9.65,13.87,5.4]);shift=2.2 if variant>=2 else 0.;tree+=np.array([1.26316*shift,shift,.49123*shift]);fork=.57*tree+.43*root+np.array([-.70,0,-.34])
 def tube(a,b,ra,rb):
  a=np.array(a);b=np.array(b);D=unit(b-a);S=unit(np.cross(D,unit([.36,.04,.9])));T=unit(np.cross(D,S));q=[]
  for p,r in ((a,ra),(b,rb)):
   row=[]
   for j in range(4 if variant>=4 else 6):
    t=j*2*np.pi/(4 if variant>=4 else 6);H=S*np.cos(t)+T*np.sin(t);k=.8+.2*np.cos(t-1.1);row.append(v(p+r*H,H,np.array([131,102,84])*k,[.89,.62]))
   q.append(row)
  for j in range(4 if variant>=4 else 6):
   k=(j+1)%(4 if variant>=4 else 6);I.extend((q[0][j],q[1][j],q[0][k],q[0][k],q[1][j],q[1][k]))
 if variant>=8:
  elbow=root*.66+fork*.34+np.array([.18,0,-.24]);tube(root,elbow,.37,.27);tube(elbow,fork,.28,.18)
  for j in range(5):
   h=1.2566*j;s0=A.ground(root[0]+.64*np.cos(h),root[2]+.64*np.sin(h));
   if s0 is not None:tube(root+.53*(elbow-root),s0-np.array([0,.05,0]),.14,.045)
 else:tube(root,fork,.275,.18)
 tube(fork,tree,.205,.085)
 # Spreading asymmetric crown banked above the near walkway, opening toward the bench.
 lobes=[(-2.05,-.39,-1.04,1.89,.76,1.25),(-1.28,.4,.23,1.43,.96,1.38),(-2.67,.35,1.22,1.62,.84,1.27),(-1.0,.84,1.65,1.42,.88,1.4),(-.25,-.10,-.52,1.80,1.03,1.43),(.65,.61,.04,1.45,.92,1.38),(1.6,-.38,-1.27,1.68,.77,1.18),(2.49,.16,-.14,1.38,.77,1.35),(1.98,.75,1.52,1.49,1.,1.45),(.36,-.31,2.58,1.67,.85,1.32),(-2.43,-.28,2.94,1.48,.81,1.29)]
 if variant>=2:
  lobes += [(-1.61,-.06,-2.11,.53,.40,.62),(.37,.65,-1.74,.70,.52,.48),(2.43,.19,-1.94,.67,.53,.57)]
 if variant>=4:
  lobes.extend([(3.85,.19,1.2,1.58,.67,1.38),(3.53,-.27,2.81,1.13,.61,1.06),(4.28,.51,1.91,1.06,.5,.98)])
 if variant>=5:
  # Longer, curved easterly scaffold limb shades the bank above the path. The low west
  # branch is short and porous, leaving a real view of the sky through the crown.
  lobes[0]=(-2.02,-.25,-.67,1.74,.74,1.08);lobes[11]=(-1.39,-.24,-1.52,.46,.35,.45)
  lobes[6]=(2.02,-.19,-1.64,1.73,.7,1.30);lobes[7]=(3.03,.12,-1.97,1.37,.73,1.19)
  lobes[13]=(3.17,.18,-3.03,1.3,.64,1.14);lobes[15]=(4.17,-.16,-2.16,1.55,.63,1.09)
  lobes[16]=(5.02,.32,-3.2,1.14,.52,.93)
 if variant>=6:
  # Keep the central walk opening sunlit; extend onto the real eastern shoulder.
  lobes[6]=(3.67,-.07,-1.25,1.55,.65,1.13);lobes[7]=(4.86,.05,-2.03,1.51,.64,1.33)
  lobes[13]=(5.64,.35,-2.62,1.32,.67,1.18);lobes[15]=(6.27,.18,-1.16,1.62,.81,1.43);lobes[16]=(6.45,.72,.17,1.31,.67,1.22)
 if variant>=7:
  lobes[6]=(2.06,-.12,-1.12,1.68,.73,1.20);lobes[7]=(3.1,.07,-1.64,1.4,.60,1.17)
 for h,(x,y,z,rx,ry,rz) in enumerate(lobes):
  c=tree+np.array([x,y,z]);rr=np.asarray([rx,ry,rz])*([.89,.88,.86] if variant>=4 else [.92,.95,.89] if variant>=2 else [1,1,1]);tube(fork+(tree-fork)*rng.uniform(.04,.38),c,.077,.028)
  if variant>=8:
   scale=(1.48 if h<11 else 1.56);yaw=rng.uniform(-3.14,3.14);tag='sun' if y>.35 else 'shade' if y<-.25 and z>-.5 else 'middle'
   d['objects'].append(dict(id='trail-oak-bough-%02d'%h,instance='oak-botany-'+tag,position=c.round(7).tolist(),size=(rr*np.array([2.1,2.52,2.12])*scale).round(7).tolist(),rotation=[0,round(float(np.sin(yaw/2)),8),0,round(float(np.cos(yaw/2)),8)]))
   # Secondary scaffold forks extend into actual geometry clusters. No solid ellipsoid and no shadow projection plane.
   D=unit(c-tree+np.array([0,.2,0]));tube(c-.36*D,c+.64*D,.04,.017)
   continue
  rings,bands=((3 if h<11 else 2),((5 if h<11 else 4) if variant>=4 else (6 if h<11 else 5)))if variant>=2 else ((4 if h%2==0 else 3),6);rows=[];seed=rng.uniform(0,6.28);tint=rng.uniform(.84,1.04)
  for i in range(rings+1):
   th=np.pi*(.017+.966*i/rings);one=[]
   for j in range(bands+1):
    al=j*2*np.pi/bands+seed;D=np.array([np.sin(th)*np.cos(al),np.cos(th),np.sin(th)*np.sin(al)]);w=1+.17*np.sin(al*3+seed)*np.sin(th)**2+.12*np.cos(3*th+np.sin(2*al));p=c+D*rr*w;col=np.array([135,174,125])*tint*(.79+.21*(1.+D[1])*.5);one.append(v(p,unit(D/rr),col,[(130+j/bands*123)/256,(2+i/rings*123)/128]))
   rows.append(one)
  for i in range(rings):
   for j in range(bands):
    a,b,c1,e=rows[i][j],rows[i][j+1],rows[i+1][j],rows[i+1][j+1];I.extend((a,b,c1,b,e,c1))
  for k in range(2 if variant>=4 else 4 if variant>=2 else 3):
   D=unit(rng.normal(size=3));q=c+D*rr*rng.uniform(1.03,1.15);t=q+unit(.4*D+rng.normal(0,.33,3)+np.array([0,-.45,0]))*.35;S=unit(np.cross(t-q,D))*.075;n=unit(np.cross(S,t-q));a=v(q,n,[145,182,137],[.124,.47]);b=v(t,n,[156,194,142],[.123,.02]);l=v((q+t)*.5+S,n,[146,186,133],[.05,.27]);r=v((q+t)*.5-S,n,[148,186,133],[.21,.27]);I.extend([a,l,r,l,b,r])
 if 3<=variant<8:
  # The sheltered trunk has fine terminal branchlets around inter-crown gaps, not an opaque polygon-edge shadow.
  for n in range(23 if variant>=4 else 16):
   j=n%len(lobes);x,y,z,rx,ry,rz=lobes[j];theta=rng.uniform(0,6.283);a=tree+np.array([x+rx*np.cos(theta)*.64,y-.15,z+rz*np.sin(theta)*.68]);b=a+np.array([np.cos(theta)*rng.uniform(.43,1.22),rng.uniform(.17,.64),np.sin(theta)*rng.uniform(.49,1.17)])
   # Four small pointed compound leaflets per sprig, with open space between silhouettes.
   for k in range(3):
    t=k/3.;q=a+(b-a)*t;arm=np.array([-np.sin(theta),rng.uniform(-.4,.4),np.cos(theta)])*(.39 if k&1 else -.36);tip=q+arm+(b-a)*.32;S=unit(np.cross(arm,[0,1,0]))*.14;M=(q+tip)*.5;no=unit(np.cross(tip-q,S));i=v(q,no,[155,192,135],[.124,.47]);j=v(tip,no,[142,180,114],[.124,.02]);l=v(M+S,no,[143,178,116],[.05,.27]);r=v(M-S,no,[160,192,138],[.21,.27]);I.extend([i,l,r,l,j,r])
 V=np.asarray(V);lo=V.min(0);hi=V.max(0);center=(lo+hi)*.5;size=(hi-lo);Pv=np.rint((V-center)/(size*.5)*32767).astype('<i2');normal=np.rint(127*np.asarray(N)).astype('i1');color=np.uint8(C);U=np.rint(np.asarray(UV)*65535).astype('<u2')
 out=np.zeros((len(V),12),dtype=np.uint8);out[:,:6]=Pv.view(np.uint8).reshape(-1,6);out[:,6:9]=normal.view(np.uint8);out[:,9:]=color
 name='windbreak-canopy-over-trail';d['meshes'].append(dict(id=name,v12=out.tobytes().hex(),i16=np.array(I,dtype='<u2').tobytes().hex(),uv16=U.tobytes().hex(),surface_map='broadleaf-crown-scan'));d['templates'].append(dict(id='trail-oak-tree',mesh='custom:'+name,material=('pearl' if variant>=8 else 'grass'),finish=('matte' if variant>=8 else 'foliage'),tint_srgb=[255,255,255],surface_roughness=.94));
 if variant>=8:
  for k in ('uv16','surface_map'):d['meshes'][-1].pop(k,None)
 d['objects'].append(dict(id='trail-shelter-oak',instance='trail-oak-tree',position=center.round(7).tolist(),size=size.round(7).tolist(),rotation=[0,0,0,1]))
 w=json.dumps(d,separators=(',',':'),ensure_ascii=False,allow_nan=False).encode();ni=sum(len(m.get('i16',''))//4+len(m.get('indices',[]))for m in d['meshes']);nv=sum(len(m.get('v12',''))//24+len(m.get('positions',[]))for m in d['meshes']);print('tree',len(V),len(I),'scene',len(w),ni,nv,len(d['objects']),flush=True);assert ni<=120000 and nv<=38000 and len(w)<=2**21-60000
 dest=Path(dest);dest.parent.mkdir(exist_ok=True,parents=True);dest.write_bytes(w)
if __name__=='__main__':apply(*sys.argv[1:])
