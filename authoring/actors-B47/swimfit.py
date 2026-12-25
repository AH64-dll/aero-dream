"""World-space off-line keyed swim retargeting. Pixel annotations are only tracking landmarks:
they are not visible themselves, drawn, sampled or saved into the scene.
Each body preserves the full rest skeleton, its existing size and water volume.
Fits projective landmarks with a soft stance prior and all-axes volume clearance limits.
"""
import sys,numpy as np
from scipy.optimize import least_squares
from scipy.spatial.transform import Rotation
def fit(d,A):
 # 3 annotated semantic features upper (beak, dorsal tip, fluke junction), two lower (beak, fluke). 
 # (Normalized from a manual film inspection; image data is not a generator input.)
 small=lambda p:[.59+float(p[0])*.35/183,.36+float(p[1])*.22/111]
 large=lambda p:[.59+float(p[0]-28)*.35/420,.36+float(p[1]-16)*.22/255]
 annot={0:(small,[(65,67),(99,17),(149,61),(40,99),(40,46)]),3:(large,[(171,173),(255,56),(374,151),(137,244),(107,124)]),9:(small,[(57,67),(95,20),(152,42),(57,100),(26,51)]),17:(large,[(153,169),(237,69),(354,73),(186,225),(64,161)]),24:(small,[(53,66),(87,25),(137,26),(79,90),(18,79)]),31:(large,[(153,176),(223,69),(334,131),(238,223),(81,230)]),40:(small,[(54,72),(78,23),(115,60),(106,89),(43,100)]),47:(small,[(51,72),(72,26),(108,50),(122,82),(51,89)]),53:(large,[(144,198),(187,83),(270,98),(333,192),(180,210)]),59:(small,[(47,75),(68,31),(98,23),(136,73),(69,93)])}
 # Lower animal is often oblique; two endpoints alone cannot resolve axial roll.
 # Visually estimated extents of its 3-D silhouette (left,right,top,bottom), not texels/plates.
 bounds2=np.array([[.619,.685,.438,.558],[.621,.683,.437,.559],[.625,.700,.457,.558],[.609,.723,.480,.560],[.606,.746,.503,.560],[.627,.768,.516,.567],[.669,.796,.512,.566],[.683,.829,.508,.557],[.700,.847,.504,.555],[.704,.852,.484,.552]])
 t0=np.asarray(list(annot));times=np.rint(t0*60/24).astype(int);times[-1]=150 # hold final velocity smoothly across shot boundary
 mp=np.asarray([[fun(item)for item in xs]for fun,xs in annot.values()])
 C=d['camera'];eye=np.asarray(C['eye']);fw=np.array(A.unit(A.sub(C['target'],C['eye'])));right=np.array(A.unit(A.cross(fw,(0,1,0))));up=np.cross(right,fw);lens=np.tan(np.deg2rad(C['fov']*.5))
 def proj(P):
  v=P-eye;depth=v@fw*lens;return np.stack([.5+.5*(v@right)/depth,.5-.5*(v@up)/depth],axis=-1)
 def fetch(track,t):
  keys=track['keys'];j=np.searchsorted([a['tick']for a in keys],t,side='right');l=keys[max(0,j-1)];r=keys[min(j,len(keys)-1)];dv=r['tick']-l['tick'];h=0 if dv<=0 else (t-l['tick'])/dv;h=h*h*(3-2*h);q0=Rotation.from_quat(l['rotation']);qr=Rotation.from_quat(r['rotation']);return q0*Rotation.from_rotvec((q0.inv()*qr).as_rotvec()*h),(1-h)*np.array(l.get('offset',[0,0,0]))+h*np.array(r.get('offset',[0,0,0]))
 lim=np.array(d['environment']['atmosphere']['water_volume']);lo,hi=lim[:3],lim[3:];ret={}
 for j in [0,1]:
  root=next(o for o in d['objects']if o['id']==f'hero-dolphin-{j}');m=next(m for m in d['meshes']if m['id']==root['mesh'].split(':')[1]);S=np.array(root['size'])/2;xyz=np.frombuffer(bytes.fromhex(m['v12']),np.uint8).reshape(-1,12)[:,:6].copy().view('<i2')/32767*S
  skin=next(s for s in d['skin']if s['mesh']==m['id']);wt=np.frombuffer(bytes.fromhex(skin['weights']),np.uint8)/255;pivot=np.array(skin['pivot'])*S
  nose=np.flatnonzero(xyz[:,0]>xyz[:,0].max()-.012);fin=np.flatnonzero(xyz[:,1]>xyz[:,1].max()-.017)
  # flukes branch on both sides from a broader peduncle, not one exterior fin tip. 
  X=xyz/S*1.05;tail=np.flatnonzero((abs(X[:,0]+.830)<.044)&(abs(X[:,2])<.070))
  feat=[nose,fin,tail]if j==0 else[nose,tail]
  old=root['animation'];oldskin=skin['track'];new=[];newtail=[];er=[];r0=np.array(root['position']);eg=(right,up,fw)
  sub=np.unique(np.r_[np.arange(0,len(X),22),np.concatenate(feat),*[np.argsort(X[:,k])[:20]for k in range(3)],*[np.argsort(X[:,k])[-20:]for k in range(3)]]);P=xyz[sub];w=wt[sub];idx={int(a):i for i,a in enumerate(sub)};fi=[[idx[int(a)]for a in c]for c in feat]
  def evaluate(v,qr,pos,ang):
   q=Rotation.from_rotvec(np.deg2rad(v[:3]))*qr;a=np.deg2rad(v[6]+ang)*w;q2=np.cos(a);s2=np.sin(a);delta=P-pivot;rot=delta.copy();rot[:,0]=delta[:,0]*q2-delta[:,1]*s2;rot[:,1]=delta[:,0]*s2+delta[:,1]*q2
   return q.apply(rot+pivot)+pos+v[3]*right+v[4]*up+v[5]*fw
  for k,t in enumerate(times):
   qr,off=fetch(old,t);qtail,_=fetch(oldskin,t);ang=np.degrees(qtail.as_rotvec()[2]);pos=r0+off;goal=mp[k,:3]if j==0 else mp[k,3:];cur=proj(evaluate(np.zeros(7),qr,pos,ang));start=np.array([cur[f].mean(0)for f in fi]);ub=np.array([32,37,35,.53,.56,.45,51])if j==0 else np.array([36,52,50,1.60,1.03,2.40,48]);prev=np.array(new[-1]['_v'])if new else np.zeros(7)
   def fun(v):
    W=evaluate(v,qr,pos,ang);xy=proj(W);pr=np.array([xy[f].mean(0)for f in fi]);hit=90*(pr-goal).ravel()
    # Keep all sampled physical geometry inside the thick world tank.
    a=np.maximum(.075-(W.min(0)-lo),0.);b=np.maximum(.075-(hi-W.max(0)),0.);limits=np.r_[a,b]*30
    reg=(v/ub)*np.array([.27,.28,.23,.15,.15,.48,.29]);change=(v-prev)/ub*np.array([.22,.22,.17,.12,.12,.12,.14]);nearPath=max(0.,W[:,0].min()-(lo[0]+.125))*.84 if j==1 else 0.
    bboxXY=np.array([xy[:,0].min(),xy[:,0].max(),xy[:,1].min(),xy[:,1].max()])
    envelope=(bboxXY-bounds2[k])*np.array([32.,32.,64.,60.]) if j==1 else []
    return np.r_[hit,limits,reg,change,nearPath,envelope]
   result=least_squares(fun,np.clip(prev,-ub+.001,ub-.001),bounds=(-ub,ub),ftol=2.e-6,xtol=5.e-6,gtol=2.e-5,max_nfev=100);v=result.x;arr=proj(evaluate(v,qr,pos,ang));end=np.array([arr[f].mean(0)for f in fi]);angs=Rotation.from_rotvec(np.deg2rad(v[:3]))*qr;ofs=off+v[3]*right+v[4]*up+v[5]*fw
   new.append({'tick':int(t),'offset':A.rd(ofs,5),'rotation':A.rd(angs.as_quat(),6),'_v':v.tolist()});newtail.append({'tick':int(t),'rotation':A.rd(A.pitch(ang+v[6]),6)});er.append([int(t),float(np.linalg.norm(start-goal,axis=1).mean()),float(np.linalg.norm(end-goal,axis=1).mean())])
  for k in new:del k['_v']
  root['animation']['keys']=new;skin['track']['keys']=newtail;ret[j]=er
 return ret
