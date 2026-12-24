"""Grounded bilateral canine metatarsals. Fit actual lower-bone chords on the mat.
Input/output local model coordinates; the shipped result remains editable, ordinary 3-D mesh and rigs.
No texture plates, source frames or third-party solver required."""
import numpy as np
from scipy.spatial.transform import Rotation
def fix(P,V):
 x,y,z=P.T;V=V.copy()
 def smooth(t):u=np.clip(t,0,1);return u*u*(3-2*u)
 # Lower and round the hip mass over the folded femur while preserving a full integrated
 # contour from the upper side of the back through mid-thigh. Toe/pad heights aren't touched.
 hip=smooth((-.18-x)/.34)*smooth((z+.015)/.17)*smooth((y+.62)/.35)*(1.-smooth((y-.10)/.27))
 V[:,1]-=.070*hip
 pelvis=smooth((-.14-x)/.25)*smooth((x+1.03)/.20)*smooth((z+.02)/.12)*smooth((y+.26)/.39)*(1-smooth((y-.24)/.18))
 V[:,2]+=.084*pelvis;V[:,0]-=.027*pelvis
 # Original crouched leg now folds in front of the far hock. Show two separate, parallel
 # ground-contacting paws. We invert the perspective to the actual floor; no screen quad.
 # A small distribution of sagittal rotation along the stifle avoids stretching the paw itself.
 O=np.array([-2.73,2.64,4.18]);aim=np.array([.68,-.35,-9.2]);fw=aim-O;fw/=np.linalg.norm(fw);rg=np.cross(fw,[0,1,0]);rg/=np.linalg.norm(rg);up=np.cross(rg,fw);l=np.tan(np.deg2rad(65)/2)
 Q=Rotation.from_euler('y',45,degrees=True);ro=np.array([-3.63616,.30044,.67209]);sc=.513
 def point(uv,local_height):
  r=fw+(uv[0]/568-.5)*2*l*rg+(.5-uv[1]/568)*2*l*up;alt=ro[1]+sc*local_height;w=O+r*(alt-O[1])/r[1];return Q.inv().apply(w-ro)/sc
 for sign,heeluv,toeuv in [(1,[58.5,537],[91.5,540]),(-1,[60.5,532.0],[94.,531.0])]:
  side=z*sign>.057
  heelmask=side&(x<-.71)&(abs(y+.642)<.07)
  toepool=side&(y<-.77)&(x<-.3);toe=toepool&(x>np.percentile(x[toepool],67))
  H=V[heelmask].mean(0);F=V[toe].mean(0);Ht=point(heeluv,H[1]);Ft=point(toeuv,F[1])
  a=(F-H)[[0,2]];b=(Ft-Ht)[[0,2]];t=np.arctan2(b[1],b[0])-np.arctan2(a[1],a[0]);t=(t+np.pi)%(2*np.pi)-np.pi
  c,s=np.cos(t),np.sin(t);L=np.sqrt((a*a).sum());ratio=np.clip(np.linalg.norm(b)/L,.82,1.20);unit=a/L
  rel=V[:,[0,2]]-H[[0,2]];ax=rel@unit;normalized=rel+ax[:,None]*unit*(ratio-1)
  yz=np.stack([c*normalized[:,0]-s*normalized[:,1],s*normalized[:,0]+c*normalized[:,1]],1)+Ht[[0,2]]
  # Smooth near-stifle transform, exact heel-to-toe landmarks through distal fifth.
  sidew=smooth((z*sign-.012)/.070);hind=smooth((-.24-x)/.22);r=smooth((-.23-y)/.38)*sidew*hind
  V[:,0]+=r*(yz[:,0]-V[:,0]);V[:,2]+=r*(yz[:,1]-V[:,2])
 # Gather each distal metatarsus around its true heel-to-toe axis, without turning
 # two strong ankle volumes into broad flat paddles. Same axis for small terminal nail shapes.
 for sign in (1,-1):
  side=z*sign>.055;hh=side&(x<-.71)&(abs(y+.642)<.07);tp=side&(y<-.77)&(x<-.30);tp&=x>np.percentile(x[tp],67)
  C=V[tp].mean(0);H=V[hh].mean(0);a=(C-H)[[0,2]];a=a/(np.linalg.norm(a)+1e-9);b=np.array([-a[1],a[0]])
  amt=smooth((-.59-y)/.215)*smooth((z*sign-.008)/.072)*smooth((-.22-x)/.22);rel=V[:,[0,2]]-C[[0,2]];lateral=rel@b
  V[:,0]-=.31*amt*lateral*b[0];V[:,2]-=.31*amt*lateral*b[1]
  V[:,1]-=.25*amt*np.maximum(0.,V[:,1]+.389)
 return V
