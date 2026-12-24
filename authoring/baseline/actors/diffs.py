from PIL import Image
from pathlib import Path
import numpy as np
imgs=[]
for v in ('marine2','noactor','nopane','jetblack'):
 p=Path('proof')/v/'s03-f31.ppm'
 if p.exists():
  im=Image.open(p);q=im.width;im=im.crop(tuple(a*q for a in (.57,.36,.94,.60))).resize((262,171));imgs.append(im)
 else:imgs.append(Image.new('RGB',(262,171)))
w,h=imgs[0].size;out=Image.new('RGB',(w*2,h*2));[out.paste(i,((j%2)*w,(j//2)*h))for j,i in enumerate(imgs)];out.save('proof/debug-fish.jpg')
