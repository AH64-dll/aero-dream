"""Pick opaque authoring geometry directly using a world-space camera ray; not a source-image operation."""
import sys,numpy as np,json
from pathlib import Path
HERE=Path(__file__).resolve().parent;sys.path.insert(0,str(HERE.parent/'working/tools/lightbake'));from world_shapes import shapes
if __name__=='__main__':
 d=json.load(open(sys.argv[1]));cam=d['camera'];eye=np.array(cam['eye']);f=np.array(cam['target'])-eye;u=lambda v:v/np.linalg.norm(v);f=u(f);r=u(np.cross(f,[0,1,0]));up=u(np.cross(r,f));tan=np.tan(cam['fov']*np.pi/360.)
 R=list(shapes(d));q=[]
 for o,k,P,ix,n in R:
  if len(ix)>0:q.append((o,k,P[ix[:,0]],P[ix[:,1]]-P[ix[:,0]],P[ix[:,2]]-P[ix[:,0]],P.min(0),P.max(0)))
 for XY in sys.argv[2:]:
  x,y=map(float,XY.split(','));dr=u(f+tan*(r*(x*2-1)+up*(1-2*y)));hits=[]
  for o,k,A,E,H,b,c in q:
   tb=(b-eye)/dr;tc=(c-eye)/dr
   if np.max(np.minimum(tb,tc))>np.min(np.maximum(tb,tc)):continue
   h=np.cross(dr,H);det=np.einsum('ij,ij->i',E,h);ok=abs(det)>1e-9;inv=np.where(ok,1/np.where(ok,det,1),0);s=eye-A;v=np.einsum('ij,ij->i',s,h)*inv;z=np.cross(s,E);w=(z@dr)*inv;t=np.einsum('ij,ij->i',H,z)*inv;ok &= (v>=0)&(w>=0)&(v+w<=1)&(t>0)
   if ok.any():hits.append((round(t[ok].min(),2),k,o['id']))
  print(XY,sorted(hits)[:3])
