from PIL import Image,ImageDraw
from pathlib import Path
import sys
sh=int(sys.argv[1]);methods=['ref','base']+sys.argv[2:];coords={4:(0,.62,.35,.98),1:(.15,.47,.42,.95),3:(.60,.36,.95,.62)};imgs=[]
for a in range(3):
 k=(sh-1)*3+a;f=[3,31,53][a]
 for met in methods:
  path=Path(f'ref/{k:02}.png' if met=='ref'else f'{met}/s{sh:02}-f{f:02}.ppm')
  if not path.exists():im=Image.new('RGB',(230,220))
  else:
   im=Image.open(path);q=im.width; im=im.crop(tuple(round(z*q)for z in coords[sh]));im.thumbnail((240,215))
  imgs.append(im.convert('RGB'))
w,h=imgs[0].size;cc=Image.new('RGB',(3*w,len(methods)*h));[cc.paste(im,((i//len(methods))*w,(i%len(methods))*h))for i,im in enumerate(imgs)];cc.save(f'proof/check{sh}.jpg',quality=88)
