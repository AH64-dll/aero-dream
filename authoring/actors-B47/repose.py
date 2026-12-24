"""As-rigid-as-possible shape preservation for an originally standing CC0 Shiba.
Soft anatomical cages for rump, forelegs, muzzle and a swept tail arc; no photos/camera-space deformations.
"""
import numpy as np
from scipy.sparse import coo_matrix,diags
from scipy.sparse.linalg import factorized
def solve(P,tri,seed):
 X,inv=np.unique(P.round(6),axis=0,return_inverse=True);T=inv[tri];nv=len(X)
 # Cotangent edge energy distributes skin shear locally instead of moving unrelated haunch
 # vertices alongside the tail. Floor, toe and muzzle contacts are included as soft constraints.
 ii=np.hstack([T[:,(a+1)%3]for a in range(3)]);jj=np.hstack([T[:,(a+2)%3]for a in range(3)]);kk=np.hstack([T[:,a]for a in range(3)])
 a=X[ii]-X[kk];b=X[jj]-X[kk];ww=np.clip(np.einsum('ij,ij->i',a,b)/np.maximum(1e-11,np.linalg.norm(np.cross(a,b),axis=1)),.10,5.0)*.5;C=coo_matrix((np.r_[ww,ww],(np.r_[ii,jj],np.r_[jj,ii])),shape=(nv,nv)).tocsr(); E=C.tocoo();I,J,W=E.row,E.col,E.data;degree=np.asarray(C.sum(1)).reshape(-1);L=diags(degree)-C
 x,y,z=X.T
 def sm(t):t=np.clip(t,0,1);return t*t*(3-2*t)
 def rotate(p,angle,pivot):co,si=np.cos(angle),np.sin(angle);q=p-pivot;return np.array([q[:,0]*co-q[:,1]*si,q[:,0]*si+q[:,1]*co,q[:,2]]).T+pivot
 # The main thorax is a solid broad coat, not a flattened spine. Roll from flank to flank.
 a=-.13-.17*sm((.32-x)/.67);co,si=np.cos(a),np.sin(a)
 Q=np.array([x*1.04, y*.91-.102, z*1.12]).T
 ys=Q[:,1]+.03;zs=Q[:,2].copy();Q[:,1]=-.03+ys*co-zs*si;Q[:,2]=ys*si+zs*co
 H=sm((x-.28)/.32)*sm((y+.06)/.33);Q=Q*(1-H[:,None])+X*H[:,None]
 strength=.28+2.5*H
 # Distal forelimbs fold forward, bind approximately rigid along each bone.
 def leg(src,dst):
  S=np.array(src);D=np.array(dst);xy=X[:,:2];scores=[];cand=[]
  for j in range(3):
   av=S[j+1]-S[j];bv=D[j+1]-D[j];l=np.linalg.norm(av);k=np.linalg.norm(bv);v=av/l;w=bv/k;n=np.array([-v[1],v[0]]);m=np.array([-w[1],w[0]])
   u=np.clip((xy-S[j])@av/(l*l),0,1);r=xy-S[j]-u[:,None]*av;scores.append((r*r).sum(1));cand.append(D[j]+u[:,None]*bv+(r@n)[:,None]*m+(r@v)[:,None]*w)
  d=np.stack(scores,1);ws=np.exp(-(d-d.min(1)[:,None])/.002);ws/=ws.sum(1)[:,None];return (np.stack(cand,1)*ws[:,:,None]).sum(1)
 fl=leg([(.278,.075),(.29,-.36),(.321,-.733),(.45,-.829)],[(.284,.035),(.311,-.287),(.694,-.368),(.894,-.372)])
 hl=leg([(-.635,.078),(-.618,-.292),(-.788,-.617),(-.616,-.822)],[(-.65,-.024),(-.408,-.176),(-.623,-.363),(-.200,-.367)])
 for isfront,q in [(True,fl),(False,hl)]:
  wx=sm((x+.11)/.24) if isfront else sm((-.205-x)/.21)
  foot=sm((-.08-y)/.30)*wx;sg=np.sign(z);near=sm((z+.04)/.13);lower=sm((-.1-y)/.61)
  q3=np.c_[q,X[:,2]+sg*(.018 if isfront else .050)*lower+near*(.150 if isfront else .313)*lower]
  q3[:,0]+=near*(.10 if isfront else .11)*lower
  q3[:,1]+=near*.010*lower
  Q=Q*(1-foot[:,None])+q3*foot[:,None];strength+=foot*(.50+4.4*sm((-.62-y)/.17))
 # Retain the curled tuft as a substantial fur volume on the floor. Rotate its FULL local
 # shape around the sacrum; do not project to a center line (which collapsed its old belly).
 tail=sm((y-.245)/.135)*sm((-.385-x)/.15)
 a0=1.78
 pp=np.array([-.70,.30,.0]);rot=rotate(X,a0,pp)-pp
 # Flatten the spiral plane into a diagonal on the floor, keep thickness. Rest center near haunch.
 d=np.array([-.783,-.155,.128]);roll=.79;tc=rot.copy();tc[:,1]=rot[:,1]*np.cos(roll)-rot[:,2]*np.sin(roll);tc[:,2]=rot[:,1]*np.sin(roll)+rot[:,2]*np.cos(roll);tc+=d
 Q=Q*(1-tail[:,None])+tc*tail[:,None];strength+=1.8*tail
 # Smooth rotation local-global using the source cotangent Laplacian and soft target anchors.
 strength*=.22
 strength[H>.998]=11.;solver=factorized((L+diags(strength)).tocsc());V=Q.copy();DX=X[I]-X[J]
 for _ in range(12):
  dy=V[I]-V[J];bary=np.zeros((nv,3,3))
  ww=W[:,None,None]*dy[:,:,None]*DX[:,None,:]
  for k in range(3):
   for f in range(3):bary[:,k,f]=np.bincount(I,weights=ww[:,k,f],minlength=nv)
  u,s,v=np.linalg.svd(bary);r=u@v;n=np.linalg.det(r)<0;u[n,:,-1]*=-1;r[n]=u[n]@v[n]
  rhs=.5*W[:,None]*np.einsum('nij,nj->ni',r[I]+r[J],DX)
  V=solver(np.stack([np.bincount(I,weights=b,minlength=nv) for b in rhs.T],1)+strength[:,None]*Q)
 # Plant low pads; smooth lower plane only affects small contact tuft, not torso.
 # The dog is resting on its folded hind leg, keeping a round/raised rear haunch instead of
 # a long supine line. Compress only the rear half toward the anchored shoulder and keep jaws true.
 rump=sm((.33-x)/.89);upper=sm((y+.44)/.43)
 V[:,0]+=.245*rump
 V[:,1]+=.151*rump*upper*(1-.77*tail)
 V[:,2]+=.075*rump*upper*sm((z+.055)/.22)
 # Reference ears are small tapered triangles; keep the unique source markings precisely on the ears.
 V[:,1]-=.072*sm((y-.655)/.19)*sm((x-.38)/.17)
 # The near hind foot is a laterally folded hock: heel left, toes toward camera/right,
 # not along the same diagonal as the spine. Splay distal toes out from the ankle.
 near=sm((z+.035)/.17);hind=sm((-.33-x)/.20);foot=near*hind*sm((-.47-y)/.20)
 tip=sm((-.665-y)/.169);V[:,0]-=foot*(.18+.11*tip);V[:,2]+=foot*(-.085+.58*tip)
 # Widen the nearer gluteus and quadriceps across the folded thigh, not the already slender
 # lower hock. Preserve a rounded back-to-knee transition (old seat flattened this to a slab).
 qhip=sm((z+.01)/.19)*sm((-.18-x)/.29)*sm((y+.55)/.25)*(1.-sm((y-.03)/.32))
 cx=-.35;cy=-.147
 V[:,0]+=.37*qhip*(V[:,0]-cx)-.053*qhip
 V[:,1]+=.49*qhip*(V[:,1]-cy)+.022*qhip
 V[:,2]+=.112*qhip
 # Source heel-toe lies along the more frontal/horizontal section of the mat.
 # A modest turn at the tibia yields a shorter, wider metatarsus and heavier grounded heel.
 qfoot=sm((z+.02)/.17)*sm((-.31-x)/.19)*sm((-.52-y)/.26)
 V[:,0]-=.057*qfoot;V[:,2]-=.125*qfoot
 distal=sm((-.55-y)/.25);V[:,1]+=.038*distal*sm((V[:,1]+.435)/.095)
 edge=V[:,1]+.388;V[:,1]=-.388+.5*(edge+np.sqrt(edge*edge+.017**2))
 from restinghind import fix
 V=fix(X,V)
 return V[inv]
