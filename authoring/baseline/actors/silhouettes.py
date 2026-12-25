from PIL import Image,ImageDraw
import numpy as np, json,struct,io,sys
from pathlib import Path
p=Path('hero/licensed/shiba.glb').read_bytes();n=int.from_bytes(p[12:16],'little');g=json.loads(p[20:20+n]);blob=p[28+n:]
def bv(i):v=g['bufferViews'][i];o=v.get('byteOffset',0);return blob[o:o+v['byteLength']]
pos=np.frombuffer(bv(0),'<f4').reshape(-1,3).copy().astype(float)[:,[2,1,0]];pos[:,2]*=-1
UV=np.frombuffer(bv(2),'<f4').reshape(-1,2);tri=np.frombuffer(bv(3),'<u4').reshape(-1,3);im=np.asarray(Image.open(io.BytesIO(bv(4))).convert('RGB')); c=im[(UV[:,1]*2048).astype(int)%2048,(UV[:,0]*2048).astype(int)%2048]
# Actual source coordinates exactly, compared against deformed pre-skin positions.
sys.path.insert(0,'hero');ns=dict(__name__='sd');sys.argv=['kit/pose_shiba.py','hero/licensed/shiba.glb','/tmp/aero-b17-actors/proof/dbg.json','hero'];exec(open('kit/pose_shiba.py').read(),ns);vs=[pos,ns['xyz']]
canvas=Image.new('RGB',(900,460),(37,42,52));d=ImageDraw.Draw(canvas)
for k,v in enumerate(vs):
 im=Image.new('RGB',(450,460),(37,42,52));dr=ImageDraw.Draw(im)
 F=tri[np.argsort(v[tri].mean(1)[:,2])];ctr=np.array([215.,229.]);sc=189.
 for t in F:
  q=(v[t][:,:2]*[1,-1]*sc+ctr);dr.polygon([tuple(z) for z in q],fill=tuple(c[t].mean(0).astype(int)))
 for a in np.arange(-1,1.1,.2):
  x=ctr[0]+a*sc;y=ctr[1]-a*sc;dr.line((x,0,x,10),fill='#ccc');dr.text((x-10,12),f'{a:.1f}',fill='#eee');dr.line((0,y,10,y),fill='#ccc');dr.text((11,y),f'{a:.1f}',fill='#eee')
 canvas.paste(im,(450*k,0))
canvas.thumbnail((750,380));canvas.save('proof/bindside.jpg')
