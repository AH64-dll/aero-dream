import sys,json,numpy as np
from pathlib import Path
from scipy.spatial.transform import Rotation
def literal(m):
 V=np.frombuffer(bytes.fromhex(m['v12']),np.uint8).reshape(-1,12)[:,:6].copy().view('<i2').astype(float)/32767.;I=np.frombuffer(bytes.fromhex(m['i16']),dtype='<u2').reshape(-1,3);return V,I
class Land:
 def __init__(self,d):
  F=lambda x:x/np.linalg.norm(x);c=d['camera'];self.E=np.array(c['eye']);self.F=F(np.asarray(c['target'])-self.E);self.R=F(np.cross(self.F,[0,1,0]));self.U=np.cross(self.R,self.F);self.f=284/np.tan(np.deg2rad(c['fov']/2));tm={t['id']:t for t in d['templates']};ms={m['id']:m for m in d['meshes']};tri=[]
  for o in d['objects']:
   m=tm.get(o.get('instance'),{}).get('mesh','').removeprefix('custom:')
   if m not in ('headland-path','earthen-walk-surface'):continue
   v,ix=literal(ms[m]);r=Rotation.from_quat(o.get('rotation',[0,0,0,1]));v=r.apply(v*np.array(o['size'])*.5)+np.array(o['position']);tri.append(v[ix])
  tri=np.concatenate(tri);self.a=tri[:,0];self.e1=tri[:,1]-tri[:,0];self.e2=tri[:,2]-tri[:,0]
 def hit(self,P,L):
  k=np.cross(L,self.e2);det=np.einsum('ij,ij->i',self.e1,k);inv=np.divide(1.,det,out=np.zeros_like(det),where=abs(det)>1e-9);s=P-self.a;u=(s*k).sum(1)*inv;r=np.cross(s,self.e1);v=(r@L)*inv;t=(r*self.e2).sum(1)*inv;ok=(abs(det)>1e-9)&(u>=0)&(v>=0)&(u+v<=1)&(t>=0)
  if ok.any():return P+L*t[ok].min()
 def cam(self,x,y):return self.hit(self.E,self.F+self.R*(x-284)/self.f-self.U*(y-284)/self.f)
 def ground(self,x,z):return self.hit(np.array([x,100.,z]),np.array([0,-1.,0]))
if __name__=='__main__':
 d=json.load(open('phys1/05.json'));A=Land(d);L=-np.array(d['lights']['sun_direction']);L=L/L[1];
 for y in [385,405,420,442,460,480,500,520,540,560]:
  print(y,[(x, p.round(2).tolist(),(p+L*5.1).round(2).tolist())for x in [165,205,235,259,290]if (p:=A.cam(x,y)) is not None])
 print('patch grounding', [(x,z,A.ground(x,z))for x,z in [(10,9),(11,9),(9,8),(10,6),(7,8),(9,5),(13,5)]])
