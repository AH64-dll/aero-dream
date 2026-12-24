"""Offline diagnostics on editable original 3D hind-leg landmarks and final grounded rear paws.
Run with the hero freeze and corresponding author sources. No film frames are read."""
import sys,json,runpy,numpy as np,tempfile,os
from pathlib import Path
from scipy.spatial.transform import Rotation
b=Path(__file__).resolve().parent;hp=Path(sys.argv[1]).resolve();scen=Path(sys.argv[2]).resolve();out=Path(sys.argv[3]).resolve();sys.path[:0]=[str(b),str(hp)]
with tempfile.TemporaryDirectory() as td:
 sys.argv=[str(b/'pose_shiba.py'),str(hp/'licensed/shiba.glb'),td+'/rig.json',str(hp)];ss=runpy.run_path(sys.argv[0]);d=json.loads(scen.read_bytes());orig=ss['P'];v=ss['xyz'];x,y,z=orig.T
 r=next(o for o in d['objects']if o['id']=='hero-shiba');c=d['camera'];eye=np.array(c['eye']);fw=np.array(c['target'])-eye;fw/=np.linalg.norm(fw);ry=np.cross(fw,[0,1,0]);ry/=np.linalg.norm(ry);up=np.cross(ry,fw);lens=np.tan(np.deg2rad(c['fov']/2));q=Rotation.from_quat(r['rotation']);world=np.array(r['position'])+q.apply(.513*v);D=world-eye;uv=np.stack([.5+.5*(D@ry)/((D@fw)*lens),.5-.5*(D@up)/((D@fw)*lens)],1)*568
 result={}
 for sign,suf in [(1,'near'),(-1,'far')]:
  side=z*sign>.057;heel=side&(x<-.71)&(abs(y+.642)<.07);toepool=side&(y<-.77)&(x<-.3);toe=toepool&(x>np.percentile(x[toepool],67));result[suf]=dict(heel=uv[heel].mean(0).round(3).tolist(),toe=uv[toe].mean(0).round(3).tolist(),min_pad_height_m=float(world[toepool,1].min()))
 result['note']='Mean selected original rig landmarks projected to a 568-square diagnostic grid; rendered geometry is physical 3-D, not frame drawings. Floor top Y=.1006 metres, no motion of the fixed rear controls.'
 out.write_text(json.dumps(result,indent=2));print(result)
