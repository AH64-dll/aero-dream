"""One physically continuous, tapered silver-cat tail. Caudal joints wag, extend and curl;
four observed landmark pairs guide reusable 3-D tracks, not a screen overlay."""
import numpy as np,math
from scipy.optimize import least_squares
from scipy.interpolate import PchipInterpolator
from scipy.spatial.transform import Rotation
def swap(d,A):
 by={o['id']:o for o in d['objects']};o=by['hero-reacher-tail'];par=by['hero-reacher'];cam=d['camera'];ec=np.array(cam['eye']);fw=np.array(A.unit(A.sub(cam['target'],ec)));rgt=np.array(A.unit(A.cross(fw,[0,1,0])));up=np.cross(rgt,fw);lens=math.tan(math.radians(cam['fov']*.5));sc=A.Scene(d)
 ts=[0,8,18,28,42,58,78,96,113,132,150];qt=[0,8,42,78,132,150]
 # Approximate anatomical mid-tail, distal tip in film coordinates. Their underlying
 # depths and turns remain constrained by constant rest tail length + continuity.
 XY=np.array([[[.348,.833],[.370,.834]],[[.348,.833],[.372,.835]],[[.365,.834],[.418,.833]],[[.354,.835],[.380,.869]],[[.359,.813],[.392,.849]],[[.358,.818],[.389,.856]]]);targets=PchipInterpolator(qt,XY,axis=0)(ts);tangent=PchipInterpolator(qt,np.array([[.015,-.003],[.014,-.002],[.016,-.002],[.002,.014],[.006,.013],[.004,.012]]),axis=0)(ts)
 def root(t):
  ks=par['animation']['keys'];i=np.searchsorted([a['tick']for a in ks],t,side='right');a=ks[max(0,i-1)];b=ks[min(len(ks)-1,i)];dt=b['tick']-a['tick'];u=(t-a['tick'])/dt if dt else 0.;u=u*u*(3-2*u);qa=Rotation.from_quat(a['rotation']);qb=Rotation.from_quat(b['rotation']);q=Rotation.from_quat(par['rotation'])*qa*Rotation.from_rotvec(u*(qa.inv()*qb).as_rotvec());p=(1-u)*np.array(a['offset'])+u*np.array(b['offset'])+par['position'];return q,p
 mid='hero-silver-tail';d['meshes']=[m for m in d['meshes']if m['id']!=mid];d['skin']=[x for x in d['skin']if x['mesh']!=mid]
 vs=np.array([[0,0,0],[-.038,-.002,.002],[-.078,-.007,.004],[-.115,-.011,.006],[-.155,-.017,.007],[-.201,-.025,.009],[-.245,-.034,.014],[-.286,-.040,.020],[-.317,-.041,.024],[-.342,-.037,.030]]);rr=[.023,.024,.023,.021,.0185,.0162,.014,.0118,.0085,.0045];m=A.Mesh();m.tube([(*v,h,1.04*h)for v,h in zip(vs,rr)],lambda p,t,u,v:A.mix((164,170,174),(231,233,233),.35+.25*u+.21*t),7);m.bounds_radius=.47;sc.mesh(mid,m);scale=sc.scale[mid];S=1.10;pivot=np.array([-.208,-.025,.009])
 o['size']=A.rd([2*S*scale]*3);o['position']=[-.054,.061,.012];o['rotation']=A.ID
 def skinw(x):z=np.clip((-np.asarray(x)-.172)/.105,0,1);return z*z*(3-2*z)
 w=skinw(np.array(m.p)[:,0]);kt=[];kr=[];prev=np.array([18.,7.,38.,32.]);box=np.array([86,64,135,112]);sp=np.array([vs[5],vs[-1],vs[-3]])*S;ws=skinw(sp[:,0]/S)
 def proj(P):
  p=P-ec;depth=p@fw*lens;return np.stack([.5+.5*(p@rgt)/depth,.5-.5*(p@up)/depth],1)
 for ti,t in enumerate(ts):
  q,p=root(t);rt=p+q.apply(o['position']);aim=targets[ti]
  def ev(v):
   rot=Rotation.from_quat(A.qmul(A.yaw(v[0]),A.pitch(v[1])));e=Rotation.from_quat(A.qmul(A.yaw(v[2]),A.pitch(v[3])));sk=Rotation.from_rotvec(ws[:,None]*e.as_rotvec());local=pivot*S+sk.apply(sp-pivot*S);Q=Rotation.from_quat(par['rotation'])*rot
   return proj(rt+Q.apply(local)),q.inv()*Q,e
  def err(v):
   pts,*_=ev(v);regs=(v-np.array([18,8,35,31]))/box*np.array([.12,.07,.10,.14]);sm=.22*(v-prev)/box;dir=pts[1]-pts[2];dir=dir/max(np.linalg.norm(dir),1.e-7);tg=tangent[ti]/np.linalg.norm(tangent[ti]);return np.r_[115*(pts[:2]-aim).ravel(),2.9*(dir-tg),regs,sm]
  v=least_squares(err,np.clip(prev,-box+.1,box-.1),bounds=(-box,box),max_nfev=75).x;_,R,E=ev(v);kr.append(dict(tick=t,rotation=A.rd(R.as_quat(),6)));kt.append(dict(tick=t,rotation=A.rd(E.as_quat(),6)));prev=v
 o['animation']=A.track(kr);d.setdefault('skin',[]).append(dict(mesh=mid,pivot=A.rd(pivot/scale),weights=np.rint(w*255).astype(np.uint8).tobytes().hex(),track=A.track(kt)));A.compact(d)
