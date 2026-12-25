"""Map the actual CC0 cat's torso onto the staged reward-reaching actor.
Resection native UV/glTF triangles by horizontal cut planes: each cylindrical sample casts against the
first actual glTF surface. Surface radius informs the small editable torso shape, not a camera texture.
"""
import math,numpy as np,zlib
from PIL import Image
def rebuild(d,A,assets):
 P,UV,T,tx=assets('silvertabby');p=P[:,[2,1,0]].copy();p[:,2]*=-1
 sp=p[T];sy=sp[:,:,1];img=np.asarray(tx[0].convert('RGB'))
 K=128;yrows=np.linspace(-.623,.212,K);a=2*np.pi*(np.arange(K)+.5)/K # angular original +X to +Z
 dir=np.c_[np.cos(a),np.sin(a)];rad=[];rows=[];sides=[];texlen=img.shape[0]
 for ny in yrows:
  tf=T[(sy.min(1)<=ny)&(sy.max(1)>ny)];q=p[tf];u=UV[tf];sel=[];at=[]
  for tri,uv in zip(q,u):
   v=[];ru=[]
   for j in range(3):
    k=(j+1)%3
    if (tri[j,1]>ny)==(tri[k,1]>ny):continue
    f=(ny-tri[j,1])/(tri[k,1]-tri[j,1]);v.append((tri[j]*(1-f)+tri[k]*f)[[0,2]]);ru.append(uv[j]*(1-f)+uv[k]*f)
   if len(v)==2:sel.append(v);at.append(ru)
  if not sel:raise ValueError('no source torso boundary')
  S=np.array(sel);U=np.array(at);xx=S[:,:,0].flatten();ctr=np.array([.48*(np.percentile(xx,8)+np.percentile(xx,92)),.0]);p0=S[:,0]-ctr;seg=S[:,1]-S[:,0]
  cr=lambda v,w:v[...,0]*w[...,1]-v[...,1]*w[...,0]
  den=cr(dir[:,None,:],seg[None,:,:]);den=np.where(abs(den)<1e-12,1e-12,den);dist=cr(p0,seg)[None,:]/den;interp=cr(p0[None,:,:],dir[:,None,:])/den
  vv=np.where((dist>.025)&(interp>=0)&(interp<=1),dist,1.e6);ix=vv.argmin(1);fac=interp[np.arange(K),ix];r=vv.min(1);assert max(r)<5;uv=U[ix,0]+fac[:,None]*(U[ix,1]-U[ix,0]);raw=img[(uv[:,1]*texlen).astype(int)%texlen,(uv[:,0]*img.shape[1]).astype(int)%img.shape[1]].astype(float);L=raw@np.array([.215,.715,.07])
  # Preserve broad feline flank/chest transition while neutralizing the cropped scan's brown tint.
  v=(.73*L+110);chest=np.maximum(0.,np.cos(a-.11))**1.65;v=v*(1.-.13*chest)+237*.13*chest
  rows.append(np.stack([v-.5,v,v+1.5],1).clip(52,243).astype('uint8'));rad.append(r)
 chart=np.array(rows);R=np.array(rad);cols=128;norm=np.empty_like(chart);uu=np.roll(chart[:,:,0].astype(float),1,1);vv=np.roll(chart[:,:,0].astype(float),-1,1);du=(vv-uu)/374;dy=np.gradient(chart[:,:,1].astype(float),axis=0)/195
 v=np.stack([-du,-dy,np.ones_like(du)],2);v=v/np.linalg.norm(v,axis=2,keepdims=True);nor=np.uint8(np.clip(np.rint(127.5+127.5*v),0,255));orm=np.empty_like(chart);orm[:]=[248,231,0]
 id='mint-silver-torso';d['surface_maps'].append(dict(id=id,width=K,height=K,albedo_z=zlib.compress(chart.tobytes(),9).hex(),normal_z=zlib.compress(nor.tobytes(),9).hex(),orm_z=zlib.compress(orm.tobytes(),9).hex(),wrap='repeat'))
 # Envelopes fit the existing attachment joints; preserve neck/shoulder openings.
 na=12;ny=11;st=np.array([[0,-.026,-.012,.051,.062],[.10,-.026,.021,.071,.07],[.22,-.018,.071,.088,.077],[.36,-.006,.129,.084,.075],[.55,.005,.202,.063,.07],[.69,.018,.263,.072,.076],[.82,.034,.31,.072,.072],[.91,.051,.35,.060,.062],[1,.074,.384,.043,.045]])
 V=[];utu=[];ix=[];radii=[]
 for row in range(ny+1):
  t=row/ny;rx,zz,ax,az=[np.interp(t,st[:,0],st[:,i]) for i in [1,2,3,4]];pr=R[round(t*(K-1))];theta=np.arange(na)/na*2*np.pi
  med=np.median(pr);adapt=.86+.14*np.clip(pr[np.round(np.arange(na)/na*K).astype(int)%K]/med,.70,1.30)
  pp=np.stack([rx+ax*adapt*np.cos(theta),np.ones(na)*zz,az*adapt*np.sin(theta)],1);radii.append(pp)
 for r,pp in enumerate(radii):
  prev=radii[max(0,r-1)];after=radii[min(ny,r+1)];idx=[]
  for j in range(na+1):
   jj=j%na;v=pp[jj];circ=pp[(jj+1)%na]-pp[(jj-1)%na];long=after[jj]-prev[jj];no=np.cross(long,circ);no/=np.linalg.norm(no);idx.append(len(V));V.append((v,no));utu.append((j/na,(r*(K-1)/ny+.5)/K))
  if r:
   for j in range(na):
    b=(r-1)*(na+1)+j;c=r*(na+1)+j;ix.extend([b,c,c+1,b,c+1,b+1])
 # End caps are closed world geometry, preserve clipped seam not viewpoint.
 for r,sgn in [(0,-1),(ny,1)]:
  c0=len(V);V.append((radii[r].mean(0),[0.,sgn,0.]));utu.append((.5,.005 if r==0 else .995))
  for i in range(na):
   j=(i+1)%na;u=r*(na+1)+i;v=r*(na+1)+j;ix.extend([c0,u,v]if sgn<0 else[c0,v,u])
 s=max(np.abs(np.array([v for v,n in V])).max(),.39);xyz=np.array([v for v,n in V])/s;N=np.array([n for v,n in V]);raw=np.concatenate([np.rint(xyz*32767).astype('<i2').view(np.uint8).reshape(-1,6),np.rint(N*127).astype('i1').view(np.uint8),np.full((len(V),3),255,'u1')],1)
 m=next(m for m in d['meshes']if m['id']=='hero-silver-body');m.update(v12=raw.tobytes().hex(),i16=np.asarray(ix,'<u2').tobytes().hex(),uv16=np.rint(np.clip(utu,0,1)*65535).astype('<u2').tobytes().hex(),surface_map=id);n=next(o for o in d['objects']if o['id']=='hero-reacher');n['size']=[round(2.*1.10*s,6)]*3
