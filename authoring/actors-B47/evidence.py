"""Independent geometry/control invariant measurements over EVERY authored simulation tick.
Does not replace offscreen pixel renders. No imports of either game actor authoring module."""
from pathlib import Path
import json,math,sys,numpy as np
from scipy.spatial.transform import Rotation
root=Path(sys.argv[1]);out=Path(sys.argv[2])
I=np.array([0.,0.,0.,1.]);Z=np.zeros(3)
def slerp(q1,q2,u):
 a,b=np.asarray(q1),np.asarray(q2);co=np.dot(a,b);b=b if co>=0 else -b;co=min(1.,abs(co));u=np.asarray(u)
 if co>.9995:k1,k2=1.-u,u
 else:a0=np.arccos(co);k1,k2=np.sin((1.-u)*a0)/np.sin(a0),np.sin(u*a0)/np.sin(a0)
 ret=k1[...,None]*a+k2[...,None]*b;return ret/np.linalg.norm(ret,axis=-1,keepdims=True)
def query(tr,t):
 if not tr:return Z,I
 keys=tr['keys'];j=np.searchsorted([k['tick']for k in keys],t,side='right');a=keys[max(0,j-1)];b=keys[min(len(keys)-1,j)];div=b['tick']-a['tick'];h=0 if not div else np.clip((t-a['tick'])/div,0,1)
 if tr.get('interpolation')=='smoothstep':h=h*h*(3.-2*h)
 a0=np.array(a.get('offset',Z));b0=np.array(b.get('offset',Z));return a0+(b0-a0)*h,slerp(a.get('rotation',I),b.get('rotation',I),h)
def world(o,by,t):
 if 'parent'in o:p0,q0=world(by[o['parent']],by,t)
 else:p0,q0=Z,Rotation.identity()
 off,track=query(o.get('animation'),t);return p0+q0.apply(np.array(o['position'])+off),q0*Rotation.from_quat(o.get('rotation',I))*Rotation.from_quat(track)
def positions(m):
 if 'v12'in m:return np.frombuffer(bytes.fromhex(m['v12']),np.uint8).reshape(-1,12)[:,:6].copy().view('<i2').astype(float)/32767
 return np.array(m['positions'])
def skin_d(d,mm,t,m):
 h=next((g for g in d.get('skin',[])if g['mesh']==m['id']),None);P=mm[m['id']]
 if h is None:return P
 pivot=np.array(h['pivot']);weights=np.frombuffer(bytes.fromhex(h['weights']),np.uint8);_,q=query(h['track'],t);tab=Rotation.from_quat(slerp(I,q,np.arange(256)/255)).as_matrix();return pivot+np.einsum('nij,nj->ni',tab[weights],P-pivot)
res={'ticks_per_shot':151,'frame_keypoints':[3,17,31,53],'notes':'Independent source-space pose/skin invariants, separate from matching native engine receipts.'}
for n in [1,3,4]:
 d=json.loads((root/f'{n:02}.json').read_bytes());by={o['id']:o for o in d['objects']};meshes={m['id']:m for m in d['meshes']};mm={m:positions(x)for m,x in meshes.items()};marg=[];maxx=0.;ankle=[];foot0={};contact={};ground=[];uvmesh=[m for m in d['meshes']if m.get('surface_map')]
 for m in uvmesh:
  assert len(bytes.fromhex(m['uv16']))//4==len(mm[m['id']]);assert any(v['id']==m['surface_map']for v in d['surface_maps'])
 for t in range(151):
  for g in d.get('skin',[]):
   P=skin_d(d,mm,t,meshes[g['mesh']]);maxx=max(maxx,np.abs(P).max());assert np.all(np.isfinite(P)) and np.abs(P).max()<=1.0001,(t,g['mesh'],np.abs(P).max())
  if n==3:
   lim=np.array(d['environment']['atmosphere']['water_volume']);lo,hi=lim[:3],lim[3:]
   for actor in ['hero-dolphin-0','hero-dolphin-1']:
    o=by[actor];c,q=world(o,by,t);m=meshes[o['mesh'].split(':')[1]];wpos=c+q.apply(skin_d(d,mm,t,m)*np.array(o['size'])*.5);marg.append(float(np.minimum(wpos-lo,hi-wpos).min()))
  if n==1:
   for side in ['near','far']:
    o=by['hero-planted-foot-'+side];p,q=world(o,by,t);foot0.setdefault(side,p.tolist());assert max(abs(np.array(foot0[side])-p))<1.e-7
    h=by['hero-hock-'+side];b,q2=world(h,by,t);m=meshes[h['mesh'].split(':')[1]];L=mm[m['id']][:,0].max()*h['size'][0]*.5
    pos=b+q2.apply([L,0.,0.]);target=p+Rotation.from_quat(by['hero-reacher']['rotation']).apply([-.033,0,0])+[0,.034,0];ankle.append(np.linalg.norm(pos-target))
   if t==76:
    for sg,ob in [(1,'fridge-coin'),(-1,'fridge-coin')]:
     id='hero-forefinger-'+str(sg+1)
     if id in by:
      g=by[id];b,q=world(g,by,t);m=meshes[g['mesh'].split(':')[1]];L=mm[m['id']][:,0].max()*g['size'][0]*.5;tip=b+q.apply([L,0.,0.])
     else:
      # True mesh skin, not a theoretical object transform: average the terminal cap in world space.
      g=by['hero-paw-'+str(sg+1)];b,q=world(g,by,t);m=meshes[g['mesh'].split(':')[1]];X=mm[m['id']];idx=np.flatnonzero(X[:,0]>X[:,0].max()-.00015);skin=skin_d(d,mm,t,m)[idx];tip=b+q.apply((skin*np.asarray(g['size'])*.5).mean(0))
     o=by[ob];p0,q0=world(o,by,t);cta=p0+q0.apply([.012 if sg==1 else -.031,.019 if sg==1 else -.013,.025 if sg==1 else .019]);contact[ob+('-press' if sg==1 else '-bezel support')]=dict(targetGap_m=float(np.linalg.norm(tip-cta)),tip_m=tip.tolist(),centerOffset_magnitude_m=float(np.linalg.norm(tip-p0)))
  if n==4:
   o=by['hero-shiba'];c,q=world(o,by,t);m=meshes[o['mesh'].split(':')[1]];wpos=c+q.apply(skin_d(d,mm,t,m)*np.array(o['size'])*.5);ground.append(float(wpos[:,1].min()))
 res[str(n)]={'uvMappedMeshes':[m['id']for m in uvmesh],'skinMaxAbsCoordinate':float(maxx)}
 if n==1:res[str(n)].update(plantedFootPositions_m=foot0,forepawContactAtTick76=contact,maxHockToFootIKDriftBetweenKeys_m=float(max(ankle)))
 if n==3:res[str(n)].update(minWettedBodyClearance_m=min(marg))
 if n==4:res[str(n)].update(minSoleWorldHeight_m=min(ground),maxSoleWorldHeight_m=max(ground))
out.write_text(json.dumps(res,indent=2));print(res)
