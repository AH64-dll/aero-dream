"""The reaching cat stretches her neck and carries the shoulder-blade in a continuous chest.
No action, paw contact, root motion or hind-foot planting is replaced."""
import numpy as np
def apply(d,A):
 o={a['id']:a for a in d['objects']};head=o['hero-reacher-head'];head['position']=A.rd(np.asarray(head['position'])+[.004,.028,.001]);q=A.qmul(A.yaw(-6),A.pitch(12));head['rotation']=A.rd(A.qmul(head['rotation'],q),6)
 m=next(m for m in d['meshes']if m['id']=='hero-silver-body');v=np.frombuffer(bytes.fromhex(m['v12']),np.uint8).reshape(-1,12).copy();localScale=o['hero-reacher']['size'][1]/2; xyz=v[:,:6].copy().view('<i2').astype(float)/32767*localScale
 def sm(t):u=np.clip(t,0,1);return u*u*(3-2*u)
 O=xyz.copy();h=O[:,1];w=sm((h-.09)/.32); center=np.interp(h,[-.03,.08,.16,.25,.34,.43],[-.03,-.02,0,.01,.039,.075]);dep=(O[:,0]-center)*(.04+.055*w)
 xyz[:,0]=O[:,0]-dep+.004*w;xyz[:,2]=O[:,2]*(1.-.105*sm((h-.115)/.194));xyz[:,1]+=w*.028
 # Create a new raw extent first; otherwise clipping the top would flatten the neck cap.
 new=max(localScale,np.max(abs(xyz))*1.004);v[:,:6]=np.round(xyz/new*32767).astype('<i2').view(np.uint8).reshape(-1,6)
 ix=np.frombuffer(bytes.fromhex(m['i16']),'<u2').reshape(-1,3);pn=xyz[ix];face=np.cross(pn[:,1]-pn[:,0],pn[:,2]-pn[:,0]);normal=np.zeros_like(xyz)
 for i in range(3):np.add.at(normal,ix[:,i],face)
 # Weld duplicate UV seam normals and open chart caps only where they match the original normal group.
 old=v[:,6:9].view('i1')/127;coord,ind=np.unique(np.round(O,6),axis=0,return_inverse=True)
 for j in np.unique(ind):
  if (ind==j).sum()>1:
   sel=np.flatnonzero(ind==j)
   for a in sel:
    neigh=sel[(old[sel]@old[a])>.88];normal[a]=normal[neigh].sum(0)
 for i,n in enumerate(normal):
  if np.dot(n,old[i])<0:n*=-1
  normal[i]=n/(np.linalg.norm(n)+1e-10)
 v[:,6:9]=np.round(127*normal).astype('i1').view(np.uint8);m['v12']=v.tobytes().hex();o['hero-reacher']['size']=A.rd([2*new]*3,6)
