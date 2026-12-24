"""Re-survey the walkable ceramic garden crossing with its real rounded water-side endpoint."""
from geom49 import *
from tea_room import ground_triangles,hit
import numpy as np
from scipy.interpolate import PchipInterpolator
def do(b):
 d=b.d;frame=[(302,175,180),(312,171,219),(319,177,244),(325,184,262),(332,207,268),(341,226,283),(350,239,302),(357,250,328),(365,274,355),(373,294,382),(381,312,407),(389,329,426),(398,348,444),(408,365,461),(419,382,479),(431,404,499),(442,421,516),(453,437,533),(461,447,541),(469,454,544),(475,459,541),(481,467,534),(487,480,522),(490,490,512),(491.9,500.10,501.30)]
 Y,L,R=zip(*frame);lf=PchipInterpolator(Y,L);rt=PchipInterpolator(Y,R)
 # Topological guide curves are iris-side measurements at a few chosen reference landmarks. Only
 # the physically authored 3-D ceramic sheet and support enter the saved, editable scene. Screen
 # coordinates are authoring guides; these triangles are lit/simulated/raycast from any world view.
 shape=[(-1,-.045),(-1,.006),(-.966,.052),(-.84,.106),(-.5,.134),(0,.146),(.5,.134),(.84,.106),(.966,.052),(1,.006),(1,-.045),(.91,-.101),(0,-.112),(-.91,-.101)]
 wheel=[(104,124,157),(149,166,195),(195,204,223),(218,221,237),(233,232,247),(239,237,250),(233,232,245),(216,220,236),(193,204,224),(159,179,200),(110,140,169),(96,121,148),(91,116,142),(99,127,155)]
 n=62;P=[];sections=[]
 for j in range(n):
  t=j/(n-1);yv=302+(491.9-302)*(.50-.50*cos(pi*t));L0,R0=float(lf(yv)),float(rt(yv));section=[];w=max(.021,(R0-L0)/78);roll=min(1,w**.68)
  y=.253+.125*sin(pi*(yv-302)/(491.9-302))+.07*clamp((339-yv)/37)
  ramp=clamp((354-yv)/31);ramp=ramp*ramp*(3-2*ramp)
  y=min(.692-.146*roll,y+.24*ramp);hl=y+.035*roll
  aa=b.floor(L0/568,yv/568,hl);bb=b.floor(R0/568,yv/568,hl)
  for u,h in shape:
   # Opposite the teahouse, the walkable shell has a returned, lavender ceramic apron.
   # Its outward wall bulges below foot level, rather than painting a dark stripe on the deck.
   apron=.34*max(0.,sin(pi*(yv-302)/190))**.70*(.79 if u>0 else 1.0)
   wgt=clamp((.073-h)/.115);wgt=wgt*wgt*(3-2*wgt)
   sw=u*(1+.018*clamp(1-abs(h+.012)/.08)*roll)
   p=mix(aa,bb,.5+.5*sw);section.append((p[0],y+(h-apron*wgt)*roll,p[2]))
  sections.append(section)
 m=Mesh();rows=[];nr=len(shape)
 for j in range(n):
  row=[]
  for k in range(nr):
   v=sections[j][k];dv=sub(sections[min(j+1,n-1)][k],sections[max(j-1,0)][k]);du=sub(sections[j][(k+1)%nr],sections[j][(k-1)%nr]);nor=unit(cross(dv,du))
   if (shape[k][1]>.054 and nor[1]<0)or(shape[k][1]<-.06 and nor[1]>0):nor=mul(nor,-1)
   # Top and underside use their actual continuous geometric normals; occasional terminal tip
   # vertices are tightly packed, but degenerates are filtered by the same safe linker as other art.
   row.append(m.v(v,nor,wheel[k]))
  rows.append(row)
 for j in range(n-1):
  for k in range(nr):l=(k+1)%nr;m.quad(rows[j][k],rows[j+1][k],rows[j+1][l],rows[j][l])
 for row,edge in [(rows[0],True),(rows[-1],False)]:
  center=tuple(sum(m.p[i][k]for i in row)/len(row)for k in range(3));a=m.v(center,(0,.0,-1 if edge else 1),(151,163,185))
  for k in range(nr):m.ix.extend((a,row[k],row[(k+1)%nr]))
 orig=next(o for o in d['objects']if o.get('instance')=='geo-bullnose-bridge');mm=next(m for m in d['meshes']if m['id']=='bullnose-bridge');ex=orig['position'];size=orig['size'];V=list(struct.iter_unpack('<3h3b3B',bytes.fromhex(mm['v12'])));K=[tuple(ex[k]+v[k]*size[k]/65534 for k in range(3))for v in V]
 new,c,r=m.asset('bullnose-bridge')
 if 'sky8'in mm:
  from scipy.spatial import cKDTree
  ip=cKDTree(K).query(np.asarray(m.p),k=1)[1];k=bytes.fromhex(mm['sky8']);new['sky8']=bytes(k[int(i)]for i in ip).hex()
 for key in ('uv16','surface_map'):
  if key in mm:raise ValueError('re-bind previous explicit material surface UVs before accepting new bridge topology')
 mm.clear();mm.update(new);orig['position']=rounded(c);orig['size']=rounded([r*2]*3);orig['rotation']=yaw(0)
 # Free the round end: two old stepping stones and an errant upright bunch lay on the ceramic
 # return. Move the lawn edge marginally toward the near right, retaining grounded butt contact.
 gone={'geo-obj-139','geo-obj-140','geo-obj-500','geo-obj-508','geo-obj-510'}
 for o in d['objects']:
  u,v,D=projected(b,o['position']);name=o.get('instance','');xx,yy,zz=o['position']
  if name in ('geo-wetland-sedge','geo-flower-islets','geo-waterworn-moss-stone') and .775<u<1.02 and .764<v<.887:gone.add(o['id'])
  if 'geo-obj-'in o['id'] and (o['id']in {'geo-obj-'+str(i)for i in range(134,141)}or name in ('geo-wetland-sedge','geo-waterworn-moss-stone') and xx>4 and zz>-.99):
   o['position'][0]+=.125;o['position'][2]+=.138
 d['objects']=[o for o in d['objects']if o['id']not in gone]
 # Single foreground pad visible in the target is rooted in the right turf, never in/on the bridge.
 T=ground_triangles(d,'geo-obj-134');o=next(o for o in d['objects']if o['id']=='geo-obj-138');p=hit(b,T,.947,.904)
 if p is not None:o['position']=rounded(add(p,(0,.018,0)));o['size']=[.53,.045,.34];o['rotation']=yaw(-.41)
def apply(src,out):
 d=json.load(open(src));do(Builder(d));Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
