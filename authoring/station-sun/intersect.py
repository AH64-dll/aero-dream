import numpy as np,json,sys
from scipy.spatial.transform import Rotation
from pathlib import Path
def load(p):
 d=json.load(open(p));M={m['id']:m for m in d['meshes']};T={t['id']:t for t in d['templates']};O=[];ge={}
 for o in d['objects']:
  desc={**T.get(o.get('instance'),{}),**o};s=desc['size'];mesh=desc.get('mesh','box')
  if any(k in desc.get('finish','') for k in ['glass','crystal','water','clear','frost','filtered']):continue
  if mesh not in ge:
   if mesh.startswith('custom:'):
    m=M[mesh[7:]]
    if 'v12'in m:
     b=np.frombuffer(bytes.fromhex(m['v12']),dtype=np.uint8).reshape(-1,12)[:,:6].copy().view('<i2')/32767;idx=np.frombuffer(bytes.fromhex(m['i16']),dtype='<u2')
    else:b=np.array(m['positions']);idx=np.array(m['indices'])
    ge[mesh]=b[idx.reshape(-1,3)]
   else:
    c=np.array([[6,2,7],[3,7,2],[0,4,5],[5,1,0],[4,0,6],[2,6,0],[1,5,7],[7,3,1],[4,6,7],[7,5,4],[2,0,3],[1,3,0]])
    vs=np.array([[1 if v&k else -1 for k in(4,2,1)]for v in range(8)]);ge[mesh]=vs[c].astype(float)
  R=Rotation.from_quat(desc.get('rotation',[0,0,0,1])).as_matrix();sc=np.array(desc['size'])*.5;O.append((o['id'],mesh,np.array(desc['position']),R,np.maximum(sc,1e-8)))
 return d,O,ge
def hits(P,L,O,ge):
 hits=[]
 for n,mesh,loc,R,s in O:
  p=(P-loc)@R/s;dr=L@R/s
  inv=np.divide(1.,dr,out=np.full(3,1e20),where=abs(dr)>1e-12);t0=(-1-p)*inv;t1=(1-p)*inv;lo=np.max(np.minimum(t0,t1));hi=np.min(np.maximum(t0,t1))
  if hi<.0001 or lo>hi or lo>35.:continue
  tri=ge[mesh];e1=tri[:,1]-tri[:,0];e2=tri[:,2]-tri[:,0];k=np.cross(dr,e2);det=np.einsum('ij,ij->i',e1,k);invD=np.divide(1.,det,out=np.zeros(len(det)),where=abs(det)>1e-12);s0=p-tri[:,0];u=(s0*k).sum(1)*invD;r=np.cross(s0,e1);v=(r@dr)*invD;t=(r*e2).sum(1)*invD;ok=(abs(det)>1e-12)&(u>=0)&(v>=0)&(u+v<=1)&(t>.0001)&(t<35)
  if ok.any():hits.append((round(float(t[ok].min()),3),n,mesh))
 return sorted(hits)
def examine(p):
 d,O,g=load(p);c=d['camera'];E=np.array(c['eye']);norm=lambda x:x/np.linalg.norm(x);F=norm(np.array(c['target'])-E);R=norm(np.cross(F,[0,1,0]));U=np.cross(R,F);f=284/np.tan(np.deg2rad(c['fov']/2));L=-norm(np.asarray(d['lights']['sun_direction']))
 for x in [135,199,214]:
  print('x',x)
  for y in [406,416,426,436,446,456,476,496,516,536]:
   dr=F+R*(x-284)/f-U*(y-284)/f;P=E+dr*(.030-E[1])/dr[1];h=hits(P,L,O,g);print(y,P.round(3).tolist(),[(z,n)for z,n,m in h[:3]])
if __name__=='__main__':examine(sys.argv[1])
