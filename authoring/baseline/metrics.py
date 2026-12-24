from PIL import Image
import numpy as np,json,sys
from scipy.ndimage import gaussian_filter
from pathlib import Path
w=Path(sys.argv[1]);tag=sys.argv[2];Q=Path('/tmp/aero-fidelity-loop/workers/qa'); rec=[];dic=json.load(open(Q/'gate/landmarks.json'))
for i,st in enumerate(dic,1):
 cand=w/('capture-'+tag)/('s%02d-f31.ppm'%i);base=w/'capture-freeze1'/('s%02d-f31.ppm'%i);ref=Q/'ref'/('sel%02d.png'%(4*i-1))
 if not cand.exists():continue
 arr=[np.asarray(Image.open(p).convert('RGB').resize((568,568)),dtype=np.float64)/255 for p in [ref,base,cand]];names=list(st.values())[0]
 for nm,box in names.items():
  x0,y0,x1,y1=np.round(np.array(box)*568).astype(int);vals=[]
  for a in arr:
   rgb=a[y0:y1,x0:x1]; y=rgb@np.array([.2126,.7152,.0722]);p0,p1=np.percentile(y,[5,95]);vals.append({'contrast':round(255*(p1-p0),1),'soft':round(255*abs(y-gaussian_filter(y,1.5)).mean(),2),'mu':round(y.mean()*255,1),'rgb':(rgb.mean((0,1))*255).round(1).tolist()})
  rec.append(dict(shot=i,roi=nm,ref=vals[0],r1=vals[1],new=vals[2]))
print(json.dumps(rec))
