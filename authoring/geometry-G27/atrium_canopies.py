"""Mature niwaki pads and a deeper real pod landing. All surfaces are ordinary modeled assets."""
from geom49 import *
import json,math
def do(b):
 d=b.d;b.n=4000;r=random.Random(67281);ob={o['id']:o for o in d['objects']}
 # The rock/carex fringe used to connect three islands in a scalloped band across open water.
 # Only keep greenery on the two flanking garden shoulders. Carry the middle tree (including wood)
 # on a reduced, farther-back planting island rather than a disconnected row of stones in the pond.
 gone={'geo-obj-'+str(i)for i in range(622,638)}
 for o in d['objects']:
  u,v,D=projected(b,o['position']);k=o.get('instance','')
  if k in ('geo-wetland-sedge','geo-waterworn-moss-stone') and (i:=o['id']).startswith('geo-obj-'):
   n=int(i.rsplit('-',1)[1])
   if 603<=n<=621:
    if n%3:gone.add(i)
    else:o['position'][2]-=.42;o['size']=[q*.55 for q in o['size']]
   if .760<u<1.04 and v>.52 and v<.72:
    if k=='geo-wetland-sedge':o['size'][0]*=.46;o['size'][1]*=.55;o['size'][2]*=.62
    else:o['size'][1]*=.67
  if i:=o.get('id'):
   if i.startswith('garden26-mossy-islet'):
    o['position'][1]-=.12;o['size'][1]*=.84
   if i in ['geo-obj-211','geo-obj-251','geo-obj-385']:
    o['size'][0]*=.78;o['size'][2]*=.72
 d['objects']=[o for o in d['objects']if o['id']not in gone]
 # A pine pad is a collection of overlapping, flattened branches. The frayed near edges are
 # already true needle geometry in the companion file, here we supply their dense deeper volume.
 pad=Mesh()
 def top(u,v):
  a=2*pi*u;z=(v-.5)*pi;rr=cos(z);xy=(.89+.105*sin(3*a+.31)+.094*sin(5*a-.9)+.055*sin(8*a+.34)+.039*cos(13*a))*rr
  x=xy*cos(a);zz=xy*.70*sin(a);wave=.062*sin(5*a+.8)*rr**2+.030*sin(13*a-2*v)*rr
  y=(.31 if z>=0 else .119)*sin(z)+.048*rr*(1+sin(2*a))-.057*x+.013*sin(a*11+5*v)+wave
  mixf=clamp((sin(z)+.36)*.79+.089*sin(a*7+7*v)+.089*cos(a*13+.6)+.071*sin(9*a-6*v));col=mix((18,54,33),(61,117,54),mixf)
  return (x,y,zz),col
 pad.surface(top,15,6,True);b.mesh('niwaki-whorl',pad,'pearl','foliage')
 base=(ob['geo-obj-285']['position'][0],.12,ob['geo-obj-285']['position'][2]);D=projected(b,base)[2]
 for j,(u,v,w,dz)in enumerate([(.704,.472,.052,-.45),(.766,.453,.078,-.44),(.867,.451,.072,.74),(.911,.434,.073,.06),(.805,.421,.067,-.30),(.735,.403,.052,-.27),(.851,.395,.055,.82),(.901,.378,.065,.22),(.833,.357,.069,-.20),(.796,.478,.057,-.44),(.868,.409,.064,-.55)]):
  p=b.sight(u,v,D+dz);wd=D*1.30*w
  for g in range(9):
   a=g*2.399+j*.32;z=math.sqrt((g+.2)/9)
   rad=(.52+.17*r.random())*wd*z;sc=wd*r.uniform(.43,.70);pt=add(p,(cos(a)*rad,.03+.14*(1-z)+.08*r.random(),sin(a)*.72*rad))
   b.put('niwaki-whorl',pt,(sc*1.05,sc*r.uniform(.80,1.2),sc*.96),a,id='garden27-pine-pad-'+str(b.n))
 # Lower trees on the left and center of the rear bank hide isolated straight lower glazing; leave
 # dark/light apertures where the water reaches the building. The main pine has a little sky within.
 for j,(u,v,Dp,w,h)in enumerate([(.019,.426,16.2,1.43,.84),(.078,.407,17.2,1.45,1.08),(.124,.433,17.9,1.21,1.00),(.536,.495,21.0,.86,.63),(.591,.465,21.1,1.03,.89),(.639,.492,20.1,.91,.73),(.672,.513,20.5,.89,.68),(.729,.512,20.0,.87,.63),(.801,.501,18.4,1.05,.72)]):
  p=b.sight(u,v,Dp)
  for g in range(9):
   a=2.399*g;z=math.sqrt((g+.1)/9);pt=add(p,(w*.8*z*cos(a),h*(.65*(1-z)-.10*r.random()),w*.55*z*sin(a)))
   sz=w*r.uniform(.66,.94);b.obj('geo-atr-leaves',pt,(sz*1.46,sz*h*1.12,sz*1.12),a,id='garden27-maple-'+str(b.n))
 # Expanded saucer retains the original actual doorway and navigation heights; only the low outer
 # silhouette carries the thicker lip and forward wet reveal typical of this floating pod.
 m=Mesh();c=ob['geo-obj-115']['position'];cx,cZ=c[0]+.25,c[2]-.04
 profile=[(.015,.665),(.57,.665),(.75,.655),(.846,.642),(.935,.572),(.991,.424),(1,.213),(.985,.091),(.936,-.082),(.75,-.16),(.015,-.16)]
 cols=[(177,183,190),(196,198,201),(218,219,222),(227,229,234),(216,216,232),(176,187,211),(144,157,184),(120,139,171),(95,117,138),(93,111,120),(87,104,117)]
 rows=[]
 for k,(rad,y) in enumerate(profile):
  row=[];dr=profile[min(k+1,len(profile)-1)][0]-profile[max(k-1,0)][0];dy=profile[min(k+1,len(profile)-1)][1]-profile[max(k-1,0)][1]
  for j in range(32):
   a=j*2*pi/32;asym=1+.043*cos(a-.7)+.030*sin(2*a+.9);xx=6.34*asym*cos(a);zz=4.78*asym*sin(a);nz=unit((-dy*cos(a)/6.34,dr,-dy*sin(a)/4.78))
   # scaled differential along 3-D section
   nz=unit((-dy*cos(a)/6.34,dr,-dy*sin(a)/4.78))
   row.append(m.v((cx+rad*xx,y,cZ+rad*zz),nz,cols[k]))
  rows.append(row)
 for l,h in zip(rows,rows[1:]):
  for j in range(32):m.quad(l[j],h[j],h[(j+1)%32],l[(j+1)%32])
 d['objects']=[o for o in d['objects']if o['id']!='geo-obj-115'];b.mesh('levitating-terrace',m,'pearl','pearlescent');b.put('levitating-terrace',id='garden27-pod-terrace')
def apply(src,out):
 d=json.load(open(src));do(Builder(d));Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
