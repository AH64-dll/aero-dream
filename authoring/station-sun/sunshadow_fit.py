from intersect import load
from pathlib import Path
import numpy as np,json,itertools
from PIL import Image
d,objs,geo=load('grass1/01.json');objs=[o for o in objs if o[0].startswith(('cast-station-portal-','station-return-'))and abs(o[2][2])<15];print('objects',len(objs),flush=True)
c=d['camera'];E=np.array(c['eye']);norm=lambda x:x/np.linalg.norm(x);F=norm(np.array(c['target'])-E);R=norm(np.cross(F,[0,1,0]));U=np.cross(R,F);f=284/np.tan(np.deg2rad(c['fov']/2))
XY=[(x,y)for x in(187,198,211,222) for y in (402,410,416,421,426,431,436,441,446,451,456,463,473,487)];P=np.array([E+(dr:=F+R*(x-284)/f-U*(y-284)/f)*((.030-E[1])/dr[1]) for x,y in XY])
ref=np.asarray(Image.open('/tmp/aero-fidelity-loop/workers/qa/ref/sel03.png').resize((568,568))).astype(float);Y=ref@[.213,.715,.072];target=np.array([np.mean(Y[y-2:y+3,x-2:x+3])for x,y in XY]);target=np.clip((169-target)/114,0,1)
# Subset visible near portal / ties first; other scene objects verified separately at final chosen rays.
tri=np.concatenate([(geo[m]*s)@rot.T+loc for n,m,loc,rot,s in objs]);tri=tri[(tri[:,:,2].max(1)>-10)&(tri[:,:,2].min(1)<2)&(tri[:,:,1].max(1)>.1)];print('candidate tris',len(tri),flush=True)
V0=tri[:,0];e1=tri[:,1]-V0;e2=tri[:,2]-V0;a=(P[:,None,:]-V0[None,:,:]);r=np.cross(a,e1[None,:,:]);td=np.einsum('rti,ti->rt',r,e2)
def score(sx,sz):
 L=norm(np.array([sx,1.,-sz]));k=np.cross(L,e2);det=(k*e1).sum(1);inv=np.divide(1.,det,out=np.zeros_like(det),where=abs(det)>1e-10);u=np.einsum('rti,ti->rt',a,k)*inv;v=np.einsum('rti,i->rt',r,L)*inv;t=td*inv
 hit=np.any((abs(det)>1e-10)&(u>=0)&(v>=0)&(u+v<=1)&(t>.004)&(t<26),axis=1);err=np.mean(abs(hit-target));return float(err),sx,sz,hit.astype(int).reshape(4,-1).tolist()
S=sorted(score(sx,sz)for sx in np.arange(.50,1.61,.06)for sz in np.arange(-.02,.70,.035));Path('shadow-fit.json').write_text(json.dumps(S[:30],indent=1));print('top',[(round(a,3),round(x,2),round(z,2))for a,x,z,_ in S[:12]],flush=True)
for i in [0,8,20]:
 er,x,z,_=S[i];d['lights']['sun_direction']=norm(np.array([-x,-1.,z])).round(6).tolist();day=d['lights']['daylight'];day.update(center=[-.4,1.35,-3.6],span=9.5,strength=.98,softness=.19,glazing_through=.58);p=Path(f'sunfit{i}/01.json');p.parent.mkdir(exist_ok=True,parents=True);p.write_text(json.dumps(d,separators=(',',':'),ensure_ascii=False))
