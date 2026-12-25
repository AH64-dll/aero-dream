"""Retarget a single physical neck and mandible from hand-labeled 2D landmarks.
The anchors are semantic correspondences only; no image is consumed at author/run time,
no camera-relative panels are generated, and body/feet/root remain stationary."""
import json,numpy as np
from scipy.optimize import least_squares
from scipy.spatial.transform import Rotation
def fit(d,A):
 by={o['id']:o for o in d['objects']};ms={m['id']:m for m in d['meshes']}
 frames=[0,3,10,17,24,31,40,47,53,59];ticks=np.rint(np.array(frames)*2.5).astype(int);ticks[-1]=150
 # tip of upper nose, rim of near eyelid, lower-lip tip; 568-pixel normalized square.
 ann=np.asarray([[128,487,116,475,124,490],[128,484,115,474,125,487],[127,474.5,111,464,123,480],[121.5,461,106,450,119,469],[116.5,447,100.5,442,109.5,466.5],[111.5,435.5,92,435,108.5,460],[100.5,427,85.5,433,103.5,456.5],[94.5,427,80.5,433,96,457],[97.5,428.5,86,433.5,96.5,459.5],[102.5,435,93,438,101.5,456.5]]).reshape(-1,3,2)/568
 root,neck,lower=by['hero-shiba'],by['hero-shiba-neck'],by['hero-shiba-mandible'];R=Rotation.from_quat(root['rotation']);p=np.asarray(root['position']);s=np.array(root['size'])/2
 xyz=lambda m:np.frombuffer(bytes.fromhex(m['v12']),np.uint8).reshape(-1,12)[:,:6].copy().view('<i2').astype(float)/32767
 face=xyz(ms['hero-mint-shiba-head']);tip=face[face[:,0]>face[:,0].max()-.012].mean(0)*s
 jaw=xyz(ms['hero-mint-shiba-jaw']);T=jaw[jaw[:,0]>jaw[:,0].max()-.05];jawtip=T.mean(0)*np.asarray(lower['size'])/2
 N=np.array(neck['position']);M=np.array(lower['position']);E=np.array(by['hero-natural-lid-near']['position'])
 cam=d['camera'];O=np.asarray(cam['eye']);fw=np.array(A.unit(A.sub(cam['target'],cam['eye'])));right=np.array(A.unit(A.cross(fw,[0,1,0])));up=np.cross(right,fw);lens=np.tan(np.deg2rad(cam['fov']/2))
 def project(v):delta=v-O;scale=(delta@fw)*lens;return np.stack([.5+.5*(delta@right)/scale,.5-.5*(delta@up)/scale],1)
 old=neck['animation']['keys'];ll=lower['animation']['keys']
 def at(keys,t):
  j=np.searchsorted([r['tick']for r in keys],t,side='right');a=keys[max(0,j-1)];b=keys[min(len(keys)-1,j)];x=(t-a['tick'])/max(1,b['tick']-a['tick']);x=x*x*(3-2*x);q0,q1=map(lambda k:Rotation.from_quat(k['rotation']),[a,b]);return q0*Rotation.from_rotvec((q0.inv()*q1).as_rotvec()*x)
 def geom(values):
  ya,pt,rr,ja=values;q=Rotation.from_quat(A.qmul(A.qmul(A.yaw(ya),A.pitch(pt)),A.roll(rr)));jq=Rotation.from_quat(A.pitch(ja));return project(p+R.apply(N+q.apply(np.stack([tip-N,E,M+jq.apply(jawtip)])))),q,jq
 prev=None;hkeys=[];jkeys=[];records=[]
 nominal_y=[-69,-69,-68,-67,-63,-62,-65,-66,-69,-63];nominal_p=[-39,-38,-35,-22.,-9.,22.,49,58,52,26];nominal_j=[-4,-4,-6,-16,-35,-62,-70,-68,-54,-22]
 for i,t in enumerate(ticks):
  guess=np.array([nominal_y[i],nominal_p[i],0.,nominal_j[i]]);src=ann[i]
  def fn(v):
   uv,_,_=geom(v); w=np.array([1.3,.85,1.05])[:,None];return np.r_[((uv-src)*568*w).ravel(),(v-guess)/np.array([21.,22.,11.,14.]),(v-prev)/np.array([30,40,17,30]) if prev is not None else np.zeros(4)]
  sol=least_squares(fn,guess,bounds=([-105,-76,-18,-88],[-18,79,18,-2]),max_nfev=115);v=sol.x;uv,q,qj=geom(v);hkeys.append(dict(tick=int(t),rotation=A.rd(q.as_quat(),6)));jkeys.append(dict(tick=int(t),rotation=A.rd(qj.as_quat(),6)))
  orig=project(p+R.apply(N+at(old,t).apply(np.stack([tip-N,E,M+at(ll,t).apply(jawtip)]))));records.append(dict(tick=int(t),before=np.round(orig*568,2).tolist(),after=np.round(uv*568,2).tolist(),target=np.round(src*568,2).tolist(),angles_degrees=np.round(v,1).tolist()));prev=v
 neck['animation']=dict(clip=neck['animation']['clip'],interpolation='smoothstep',keys=hkeys);lower['animation']=dict(clip=lower['animation']['clip'],interpolation='smoothstep',keys=jkeys)
 for sk in d['skin']:
  if sk['mesh'] in ('hero-mint-shiba-body','hero-mint-shiba-head'):sk['track']=neck['animation']
  if sk['mesh']=='hero-mint-shiba-buccal':sk['track']=lower['animation']
 return records
if __name__=='__main__':
 import sys
 from pathlib import Path
 sys.path.insert(0,sys.argv[3]);import actors as A
 d=json.loads(Path(sys.argv[1]).read_bytes());r=fit(d,A);Path(sys.argv[2]).write_text(json.dumps(d,separators=(',',':')));print(json.dumps(r,indent=2))
