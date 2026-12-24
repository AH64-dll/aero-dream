"""Finite real rush weave: author a repeated three-channel albedo/normal/ORM textile, plus
bound edges. Grain is anchored to the mat and filtered by hardware mipmaps. Standalone
material reusable on other furnishings. No video, screen captures or reference pixels."""
import numpy as np,sys,math,zlib,struct
def adjust(d):
 q=next(m for m in d['meshes']if m['id']=='woven-mat')
 # A tile contains eight rushes under two staggered pairs of crossing warp strings.
 W=112;Y,X=np.mgrid[:W,:W]/W;K=2*np.pi
 u=X*8 + .035*np.sin(K*(Y*2+.23)) + .002*np.sin(K*Y*17); v=Y*4+.035*np.cos(K*X);tx=np.mod(u,1)-.5;ty=np.mod(v,1)-.5
 rush=np.sqrt(np.maximum(0,1-(2*tx)**2));warp=np.exp(-(ty/.082)**2)
 # Weave crossings alternate over/under the real warp, with a side-slipped group of rushes.
 over=.5+.5*np.cos(np.pi*(np.floor(u)+np.floor(v)))
 h=.30*rush - .09*warp*(1-over) + .18*warp*over
 variation=.032*np.sin(K*(np.floor(u)/8 + .08*np.sin(K*Y)))+.032*np.cos(K*np.floor(u)*.375)
 fibr=.011*np.sin(K*(X*71+.11*np.sin(K*Y*3)))+.007*np.sin(K*(X*39-.08*np.sin(K*Y)))
 groove=np.clip((np.abs(tx)-.295)/.160,0.,1.);groove=groove*groove*(3-2*groove)
 val=.77+.23*rush-.21*groove-.15*warp*(1-over)+.12*warp*over+variation*1.7+fibr
 # Warm straw reflecting noon sun; no metallic channel. Keep the compressed compact payload.
 al=(np.array([255,215,99])*val[:,:,None]+np.array([2.,1.,0.])).clip(0,255)
 t=np.clip(.86+.05*rush-.05*warp,0,1)
 orm=np.stack([np.clip(.87+.12*rush,0,1),t,np.zeros_like(t)],2)*255
 # Unit tangent normal from the periodic weave height; signs correspond to the top-down UV bake.
 n=np.stack([-2.6*(np.roll(h,-1,1)-np.roll(h,1,1)),1.9*(np.roll(h,-1,0)-np.roll(h,1,0)),np.ones_like(h)],2);n/=np.linalg.norm(n,axis=2)[:,:,None];nr=(n*.5+.5)*255
 mp=dict(id='rush-woven-igusa',width=W,height=W,wrap='repeat')
 for name,arr in zip(['albedo_z','orm_z','normal_z'],[al,orm,nr]):mp[name]=zlib.compress(np.round(arr).astype(np.uint8).tobytes(),9).hex()
 d.setdefault('surface_maps',[]).append(mp)
 def build(mid):
  rows=[];uvals=[];ix=[]
  def quad(pts,n,color,uv):
   idx=len(rows)
   for p,c,q in zip(pts,color,uv):
    rows.append(struct.pack('<3h3b3B',*[int(np.round(x*32767)) for x in p],*[int(np.round(x*127))for x in n],*c));uvals.extend([int(np.round(q[0]*65535)),int(np.round(q[1]*65535))])
   # Cross of (last-first) x (next-first) is +Y for this x/z quad order.
   ix.extend([idx,idx+2,idx+1,idx,idx+3,idx+2])
  def out(mapped):
   m=dict(id=mid,v12=b''.join(rows).hex(),i16=np.array(ix,'<u2').tobytes().hex())
   if mapped:m.update(surface_map=mp['id'],uv16=np.array(uvals,'<u2').tobytes().hex())
   return m
  return quad,out
 quad,out=build('woven-mat');ring=[(0,0),(1,0),(1,1),(0,1)];dx=.976;dz=.745;h=.0106;nx,nz=6,7
 for j in range(nz):
  for i in range(nx):
   corners=[(dx*(-1+2*(i+a)/nx),h,dz*(-1+2*(j+b)/nz))for a,b in ring]
   grain=252+round(3*math.sin(i*1.77+j*.59));quad(corners,(0,1,0),[(grain,grain,grain)]*4,ring)
 q.clear();q.update(out(True))
 # Independent edging lips are geometry and cast/receive in the world. Binding is not
 # painted into a screen image; changing the dog's or viewer's position reveals it.
 mid='hero-bound-mat-edge';quad,out=build(mid);col=(110,90,53);oc=(145,117,69);height=.0123;outerx=1.;outerz=.7665
 def r(x0,x1,z0,z1,c,h):
  quad([(x0+(x1-x0)*a,h,z0+(z1-z0)*b)for a,b in ring],(0,1,0),[c]*4,ring)
 for side in [-1,1]:
  low,high=sorted([side*dx,side*outerx]);r(low,high,-outerz,outerz,col,height)
  low,high=sorted([side*dz,side*outerz]);r(-dx,dx,low,high,oc,height)
  # Three physically thin stitched ridges along the two actual long edges.
  for offset in [.004,.010,.018]:
   xa=side*(dx+offset);r(xa-.0008,xa+.0008,-outerz,outerz,(173,148,85),height+.0004)
 d['meshes'].append(out(False));orig=next(v for v in d['objects']if v.get('instance')=='geo-woven-mat');o=dict(id='hero-reed-edge',mesh='custom:'+mid,material='pearl',finish='matte',surface_roughness=.89)
 for k in ['size','position','rotation']:o[k]=orig[k]
 d['objects'].append(o)
