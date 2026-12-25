from PIL import Image
from pathlib import Path
import sys
w=Path(sys.argv[1]);tag=sys.argv[2];Q=Path('/tmp/aero-fidelity-loop/workers/qa')
row=355;stack=Image.new('RGB',(5*row,2*row))
for i in range(1,6):
 ref=Q/'ref'/('sel%02d.png'%(4*i-1));eng=w/('capture-'+tag)/('s%02d-f31.ppm'%i)
 if eng.exists():
  for j,p in enumerate([ref,eng]):
   img=Image.open(p).resize((row,row),Image.Resampling.LANCZOS);stack.paste(img,((i-1)*row,j*row))
stack.save(w/'audit'/('five-'+tag+'.jpg'),quality=88)
