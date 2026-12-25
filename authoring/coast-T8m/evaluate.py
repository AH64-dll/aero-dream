"""Score causal renders rather than crediting a dark tint, different camera or a baked source silhouette."""
from pathlib import Path
from PIL import Image
import numpy as np,json,hashlib,sys
def measure(folder,out,previous):
 out.mkdir(parents=True,exist_ok=True);q={};threshold=5
 for ts in (3,31,53):
  name=f's05-f{ts:02d}.ppm';images=[np.asarray(Image.open(folder/d/name),dtype=float)for d in ['act-tree8m','act-tree-off','act-legacy-off']]
  a,b,c=images;diff=abs(a-b).max(axis=-1);drc=abs(a-c).max(axis=-1);Y=np.array([.2126,.7152,.0722]);rec={}
  rec['pure_oak_changed_above5_px']=int((diff>threshold).sum());rec['pure_oak_changed_above_y330_any_code']=int((diff[:330]>0).sum());rec['complete_overlay_changed_above_y330_any_code']=int((drc[:330]>0).sum())
  for key,(x,y,x1,y1)in {'shaded_ground':(165,507,195,523),'near_opening':(260,413,292,422),'understory':(322,475,345,488),'distant_town':(180,240,246,328)}.items():
   rec[key]=[{'luma':round(float(np.median(im[y:y1,x:x1]@Y)),2),'rgb':np.median(im[y:y1,x:x1].reshape(-1,3),axis=0).astype(int).tolist()}for im in [c,b,a]]
  if (previous/name).exists():rec['all_overlay_removed_equals_canonical']=hashlib.sha256((folder/'act-legacy-off'/name).read_bytes()).digest()==hashlib.sha256((previous/name).read_bytes()).digest();assert rec['all_overlay_removed_equals_canonical']
  assert rec['pure_oak_changed_above5_px']>25000 and rec['pure_oak_changed_above_y330_any_code']<30
  assert rec['shaded_ground'][1]['luma']-rec['shaded_ground'][2]['luma']>50
  q[str(ts)]=rec
 (out/'causal-three-ticks.json').write_text(json.dumps(q,indent=2))
if __name__=='__main__':measure(*map(Path,sys.argv[1:]))
