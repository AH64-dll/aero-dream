from PIL import Image,ImageDraw
import json,sys,struct,runpy,numpy as np
from pathlib import Path
sys.path[:0]=['kit','hero'];import actors as A
s=Path('kit/pose_shiba.py').read_text();ns={};sys.argv=['kit/pose_shiba.py','hero/licensed/shiba.glb','/tmp/aero-b17-actors/proof/dbg.json','hero'];exec(s,ns);P,V=ns['P'],ns['xyz'];x,y,z=P.T
d=json.load(open('trial/04.json'));o=next(o for o in d['objects']if o['id']=='hero-shiba');q=o['rotation'];S=.95*.54;anchor=np.array(o['position']);cam=d['camera'];e=np.array(cam['eye']);fw=np.array(A.unit(A.sub(cam['target'],e)));r=A.unit(A.cross(fw,(0,1,0)));up=A.cross(r,fw);lens=np.tan(np.deg2rad(cam['fov']*.5))
def project(v):
 qv=np.asarray([A.qrot(q,j*S) for j in v])+anchor-e;return np.stack([.5+.5*(qv@r)/(qv@fw*lens),.5-.5*(qv@up)/(qv@fw*lens)],1)
marks=[('tail', (x<-.55)&(y>.53)),('rhip', (x<-.48)&(y>-.25)&(y<-.18)&(z>.15)),('rknee', (x<-.48)&(y>-.42)&(y<-.35)&(z>.13)),('near heel',(x<-.74)&(y>-.72)&(y<-.66)&(z>.12)),('near toe',(x<-.49)&(x>-.66)&(y<-.80)&(z>.10)),('far toe',(x<-.49)&(x>-.66)&(y<-.80)&(z<-.10)),('front toe',(x>.32)&(y<-.81)&(z>.10)),('other fore',(x>.32)&(y<-.81)&(z<-.10))]
for tag,mask in marks:
 w=V[mask];pos=project(w);print(tag,'local',np.round(w.mean(0),2),'screen',np.round(pos.mean(0),3),'bounds',np.round([pos.min(0),pos.max(0)],3).reshape(-1))
