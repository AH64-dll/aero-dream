"""Repose the CC0 Mint static Shiba into a crouching jaw/neck rig, sampled to vertex albedo.
No reference footage. Source GLB: https://mint.gg/free-3d-models/shiba-inu-dog .
Usage: rig-shiba.py <source.glb> <derived-rig.json>
"""
from pathlib import Path
from PIL import Image
import sys,json,struct,io,math,numpy as np
sys.path.insert(0,sys.argv[3]);import actors as A
digest='c3a8cc4c17b4f0e67ce59983cef86beec1b40f3da353dd23824630c4bfba4b61'
b=Path(sys.argv[1]).read_bytes();assert __import__('hashlib').sha256(b).hexdigest()==digest
N=struct.unpack_from('<I',b,12)[0];g=json.loads(b[20:20+N]);blob=b[28+N:]
def bv(i):
 v=g['bufferViews'][i];return blob[v.get('byteOffset',0):][:v['byteLength']]
orig=np.frombuffer(bv(0),'<f4').reshape(-1,3).astype('float64')
UV=np.frombuffer(bv(2),'<f4').reshape(-1,2);tri=np.frombuffer(bv(3),'<u4').reshape(-1,3);tex=np.asarray(Image.open(io.BytesIO(bv(g['images'][g['textures'][0]['source']]['bufferView']))).convert('RGB'),dtype=float)
h,w,_=tex.shape;u=np.mod(UV[:,0],1)*w-.5;v=np.mod(UV[:,1],1)*h-.5;uu=np.floor(u).astype(int);vv=np.floor(v).astype(int);du=(u-uu)[:,None];dv=(v-vv)[:,None]
c=(1-dv)*((1-du)*tex[vv%h,uu%w]+du*tex[vv%h,(uu+1)%w])+dv*((1-du)*tex[(vv+1)%h,uu%w]+du*tex[(vv+1)%h,(uu+1)%w])
# Source Y-up +Z-forward -> local Y-up +X-forward with determinant +1.
P=orig[:,[2,1,0]];P[:,2]*=-1
xyz=P.copy();x,y,z=P.T
def smooth(a):z=np.clip(a,0,1);return z*z*(3-2*z)
def blend(a,b,q):return a+q*(b-a)
# Analytic inverse bind along each sagittal leg. Rigid segment rotations preserve the
# ankle's thickness as forearms and back paws are laid flat on the mat.
def retarget_leg(start,dest):
 S=np.array(start);D=np.array(dest);p=np.stack([x,y],axis=1);scores=[];cand=[]
 for i in range(len(S)-1):
  sv=S[i+1]-S[i];dv=D[i+1]-D[i];sl=np.linalg.norm(sv);dl=np.linalg.norm(dv);vs=sv/sl;vd=dv/dl;ns=np.array([-vs[1],vs[0]]);nd=np.array([-vd[1],vd[0]])
  t=np.clip((p-S[i])@sv/(sl*sl),0,1);s0=S[i]+t[:,None]*sv;d0=D[i]+t[:,None]*dv
  residual=p-s0;scores.append((residual**2).sum(1));cand.append(d0+(residual@ns)[:,None]*nd+(residual@vs)[:,None]*vd)
 # Blend between nearest bone candidates near elbows and knees, no discontinuity at influence seams.
 dist=np.stack(scores,1);rel=dist-dist.min(1)[:,None];ws=np.exp(-rel/.006);ws/=ws.sum(1)[:,None]
 return (np.stack(cand,axis=1)*ws[:,:,None]).sum(1)
ff=retarget_leg([(.286,.11),(.293,-.30),(.296,-.69),(.425,-.823)],[(.285,.11),(.330,-.208),(.765,-.338),(.924,-.339)])
hh=retarget_leg([(-.640,.13),(-.588,-.31),(-.805,-.60),(-.651,-.823)],[(-.631,.11),(-.365,-.114),(-.535,-.295),(-.003,-.352)])
wf=smooth((x+.115)/.31)*smooth((.096-y)/.20);wh=(1-smooth((x+.28)/.29))*smooth((.14-y)/.26)
xyz[:,0]=x+wf*(ff[:,0]-x)+wh*(hh[:,0]-x);xyz[:,1]=y+wf*(ff[:,1]-y)+wh*(hh[:,1]-y)
spread=smooth((.095-y)/.64);xyz[:,2]=z+np.sign(z)*(.093*wf+.205*wh)*spread + smooth(30*z)*(.125*wf+.34*wh)*smooth((-.66-y)/.16)
# Recline and open the pelvis; the belly and sternum lie on the mat while planted paws
# keep their world height. Preserve the scroll of the hind toes, rather than sitting on them.
torso=smooth((y+.25)/.24)*(1-.82*smooth((x-.37)/.34))
xyz[:,1]-=(.147+.047*smooth((x+.38)/.65))*torso
hip=smooth((-.10-x)/.40)*smooth((y+.36)/.35);ang=.18*hip
dx=xyz[:,0]+.23;dz=xyz[:,2].copy();xyz[:,0]=-.23+np.cos(ang)*dx+np.sin(ang)*dz;xyz[:,2]=-np.sin(ang)*dx+np.cos(ang)*dz

# Splay the camera-side hock out onto the woven mat; support the pelvis on that hip.
side=smooth((z+.01)/.19); lower=smooth((.085-y)/.50)
xyz[:,2]+=.205*wh*side*lower+.089*wf*side*lower
xyz[:,0]+=.104*wh*side*lower+.057*wf*side*lower
# Longitudinal roll, increasing at hip away from the neck: expose the pale chest/inner flank
# to the camera rather than presenting the narrow spine upward.
w=smooth((.46-x)/.71)*smooth((y+.29)/.30)
a=-.43*w;dy=xyz[:,1]+.095;dz=xyz[:,2].copy()
xyz[:,1]=-.095+np.cos(a)*dy-np.sin(a)*dz
xyz[:,2]=np.sin(a)*dy+np.cos(a)*dz
# Plump the foreshortened near thigh; preserve the heel and front pads' contact.
xyz[:,2]+=.075*wh*side*smooth((y+.55)/.23)
# Lower the bushy tail onto the mat while retaining its natural curve and coat.

wt=smooth((-.385-x)/.145)*smooth((y-.160)/.14)
tt=smooth(((y-.157)+.18*(-x-.55))/.52)
tx=-.643-.385*tt+.50*(x+.68);ty=.13-.44*np.sin(tt*np.pi*.49)+.14*(y-.17-.48*tt)
tz=.19+.29*tt+.46*z
xyz[:,0]=blend(xyz[:,0],tx,wt);xyz[:,1]=blend(xyz[:,1],ty,wt);xyz[:,2]=blend(xyz[:,2],tz,wt)
# Extreme standing tail cap now rests slightly above the planted ankle plane.
from repose import solve
xyz=solve(P,tri,xyz)
xyz[:,1]=np.maximum(xyz[:,1],-.388)
# Partition articulated head emerging from neck and lower jaw at the actual mouth line.
cent=P[tri].mean(axis=1);cx,cy,cz=cent.T
neckline=.548-.46*(cy-.16)
head=(cx>neckline)&(cy>.035)|(cy>.51)&(cx>.10)
jawline=.326+.175*(cx-.575)
lo=head&(cx>.613)&(cy<jawline)&(cy>.245)
parts={'body':~head,'head':head&~lo,'jaw':lo}
# Weld and decimate per part, preserving denser muzzle, eyes and ears; geometry stays editable.
K=.54;headpivot=np.array([.354,.218,0]);jawpivot=np.array([.573,.307,0])
weights_out={};doc={'meshes':[]};sc=A.Scene({'objects':[],'meshes':[]});sizes={}
for name,choose in parts.items():
 tri0=tri[choose];used=np.unique(tri0.ravel());local=P[used];cell=.052 if name=='body' else .025
 ids=np.round(local/cell).astype(int);uniq,group=np.unique(ids,axis=0,return_inverse=True);cnt=np.bincount(group)
 pos=np.stack([np.bincount(group,weights=xyz[used,j])/cnt for j in range(3)],axis=1)
 clr=np.stack([np.bincount(group,weights=c[used,j])/cnt for j in range(3)],axis=1)
 from_orig=np.zeros(len(P),dtype=int);from_orig[used]=group;F=from_orig[tri0];F=F[(F[:,0]!=F[:,1])&(F[:,0]!=F[:,2])&(F[:,1]!=F[:,2])]
 cross=np.cross(pos[F[:,1]]-pos[F[:,0]],pos[F[:,2]]-pos[F[:,0]]);keep=np.linalg.norm(cross,axis=1)>1e-8;F=F[keep];cross=cross[keep]
 normal=np.zeros_like(pos)
 for k in range(3):np.add.at(normal,F[:,k],cross)
 n=np.linalg.norm(normal,axis=1);normal/=np.maximum(1e-10,n[:,None]);normal[n<1e-9]=[0,1,0]
 # Source is closed textured geometry; preserve its short reddish back, cream undercoat and black nose.
 m=A.Mesh();pivot=jawpivot if name=='jaw' else np.zeros(3)
 colors=np.clip(clr,0,255)
 # Preserve sunlit cream cheeks and paws; warm orange guard hair without flattening natural mask.
 red=np.clip((colors[:,0]-colors[:,2]-10)/85,0,1)
 colors[:,0]+=16*red;colors[:,1]+=10*red
 # Pale feathering along the underside/body contact and pointed end of the tail.
 ax=np.bincount(group,weights=local[:,0])/cnt;ay=np.bincount(group,weights=local[:,1])/cnt;az=np.bincount(group,weights=local[:,2])/cnt
 pale=.66*smooth((-.31-ax)/.27)*smooth((-.015-ay)/.30)*smooth((ay+.63)/.27)*smooth((az+.055)/.16)
 pale=np.maximum(pale,.87*smooth((ax+.04)/.27)*smooth((-.17-ay)/.44))
 tip=.6*smooth((-.40-ax)/.24)*smooth((ay-.47)/.17)
 for k,tgt in enumerate((236,209,158)):colors[:,k]=blend(colors[:,k],tgt,np.maximum(pale,tip))
 m.p=[tuple(q) for q in (pos-pivot)*K];m.n=[tuple(q)for q in normal];m.c=[tuple(np.uint8(np.clip(q,0,255)))for q in colors];m.ix=list(map(int,F.ravel()))
 if name!='jaw':
  xx=np.bincount(group,weights=local[:,0])/cnt;yy=np.bincount(group,weights=local[:,1])/cnt
  ww=smooth((xx+.45*yy-.14)/.52)*smooth((yy+.18)/.27)
  # Include a conservative normalized rest AABB for skin excursions. Unused bound marker is
  # mathematically unnecessary during render but avoids changing unrelated normalizer semantics.
  m.bounds_radius=.83
  weights_out['hero-mint-shiba-'+name]=np.uint8(np.round(255*ww)).tobytes().hex()
 if name=='jaw':
  # New modeled tongue, enamel and interior floor of reposed oral cavity.
  m.tube([(.015,.012,0,.009,.019),(.044,.016,0,.018,.041),(.089,.023,0,.012,.044),(.124,.027,0,.01,.035),(.149,.032,0,.005,.027)],(78,42,47),12)
  m.tube([(.042,.035,0,.006,.014),(.076,.037,0,.009,.027),(.115,.038,0,.011,.030),(.144,.040,0,.008,.025),(.160,.037,0,.004,.014)],(197,109,115),12)
  for sign in (-1,1):m.tube([(.119,.035,.032*sign,.009,.008),(.122,.047,.034*sign,.006,.004),(.125,.056,.036*sign,.001,.001)],(243,230,198),6)
 n='hero-mint-shiba-'+name;sc.mesh(n,m);print(n,len(m.p),len(m.ix)//3)
A.compact(sc.d)
meta={'meshes':sc.d['meshes'],'scales':sc.scale,'head':[round(float(z),5) for z in K*headpivot],'jaw':[round(float(z),5)for z in K*(jawpivot-headpivot)],'lift':.388*K,'source':'https://mint.gg/free-3d-models/shiba-inu-dog','weights':weights_out,'sourceSha256':digest,'license':'CC0-1.0'}
# Bind-space landmarks explicitly tied to the licensed source atoms, not a camera.
vn=np.frombuffer(bv(1),'<f4').reshape(-1,3).astype(float)[:,[2,1,0]].copy();vn[:,2]*=-1
eye=[]
for sign in (-1,1):
 q=(x>.68)&(x<.805)&(y>.515)&(y<.612)&(z*sign>.07)&(c.mean(1)<72)
 cen=np.average(P[q],axis=0,weights=86.-c[q].mean(1));v0=np.average(vn[q],axis=0,weights=86.-c[q].mean(1));v0/=np.linalg.norm(v0)
 eye.append(dict(center=cen.tolist(),normal=v0.tolist(),side='near' if sign==1 else 'far'))
nails={}
for front in [False,True]:
 for s0 in [1,-1]:
  q=(y<-.75)&(z*s0>.055)&((x>.01)if front else(x<-.2));vv=xyz[q];rr=P[q];dt=vv[rr[:,0]>=np.quantile(rr[:,0],.84)].mean(0)-vv[rr[:,0]<=np.quantile(rr[:,0],.28)].mean(0);dt[1]=0.;dt/=np.linalg.norm(dt);items=[]
  for j in range(3):
   bins=np.quantile(rr[:,2],[.05,.32,.68,.95]);mk=(rr[:,2]>=bins[j])&(rr[:,2]<=bins[j+1]);xs=rr[mk,0];foot=vv[mk];toe=foot[xs>=np.quantile(xs,.85)].mean(0);items.append([toe.tolist(),dt.tolist(),float(np.ptp(foot[:,2])*.26)])
  nails[('fore'if front else'hind')+str(s0)]=items
meta['eyelids']=eye;meta['nails']=nails
Path(sys.argv[2]).write_text(json.dumps(meta,separators=(',',':')))
