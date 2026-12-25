"""Real 3D cliff meadow, coastal crown and an uncovered bench seat under the actual tree.
No footage, billboards, environment image substitutions, or view-locked lights. Camera is used only
as an artist's composition guide when converting planting stations to immutable world transforms.
"""
import sys,math,json,random,struct
from pathlib import Path
T=Path(__file__).parent;sys.path.insert(0,str(T))
from geometry_kit import *
def author(d):
 b=Builder(d);r=random.Random(398265);floor0=lambda u,v:b.floor(u,v,5.35+.48*sin(4.2*u)+.37*cos(10.2*u+v*1.8)-.43*(v-.65))
 e=d['camera']['eye'];f=unit(sub(d['camera']['target'],e));R=unit(cross(f,(0,1,0)));U=cross(R,f);q=math.tan(math.radians(d['camera']['fov']/2))
 def proj(p):
  t=sub(p,e);return (.5+.5*dot(t,R)/dot(t,f)/q,.5-.5*dot(t,U)/dot(t,f)/q)
 def crest(u):return .642+.070*u+.045*sin(4.6*u)-.031*cos(2*pi*u)+.012*sin(22*u)
 def path(v):return .285+.26*math.exp(-((v-.72)/.112)**2)+.105*math.exp(-((v-.842)/.082)**2)
 def smin(x):return min(1,max(0,x))
 land_o=next(x for x in d['objects']if x.get('instance')=='geo-headland-path')
 land=next(m for m in d['meshes']if m['id']=='headland-path');vv=bytearray.fromhex(land['v12'])
 for j in range(0,len(vv),12):
  p=add(land_o['position'],[s*n/65534 for s,n in zip(land_o['size'],struct.unpack_from('<3h',vv,j))]);u,v=proj(p);x,y,z=p
  w=.039+.118*max(0,v-.63); wiggle=.009*sin(x*1.87+.8*cos(z))+.009*cos(z*2.4+x*.7)
  dist=abs(u-path(v))+wiggle
  blend=smin((dist-w+.018)/.04);blend=blend*blend*(3-2*blend)
  far=.5+.5*cos(x*.87+z*.57+.86*sin(z*1.68));herb=.5+.5*sin(x*1.8-z*1.66)
  grass=mix((75,123,44),(133,174,66),far*.64+herb*.22);soil=mix((157,132,116),(202,177,150),.5+.44*cos(x*1.6+z))
  color=mix(soil,grass,blend);vv[j+9:j+12]=bytes(rgb(color))
 land['v12']=vv.hex()
 seat=next(x for x in d['objects']if x.get('instance')=='geo-cast-overlook-seat');seat['rotation']=yaw(2.51);seat['position'][1]+=.08
 seat['size'][2]*=.89
 for templ in d['templates']:
  if templ['id']=='geo-headland-path':templ['surface_roughness']=.94
  if templ['id']=='geo-cast-overlook-seat':templ['surface_roughness']=.49
 # A mature shady tree is a crown, not the outline of eleven independent sprigs. Pinch top limbs
 # towards their apex and leave the outer branches thicker and lower to make the underside read.
 for o in d['objects']:
  if o.get('instance') not in ('geo-coast-leaves','geo-inner-oak-leaves','geo-shadowed-oak-leaves') or o['size'][0]<1.13:continue
  x,y,z=o['position']; u,v=proj((x,y,z))
  if y<9:continue
  hi=smin((y-14)/5);o['position'][0]-=(.95*hi+.14)*max(0,min(1,(u-.16)/.20));o['position'][1]+=.10*hi-.24*(1-hi)
  o['size'][1]*=1.08
 # Many smaller 3D sprays are concentrated at the edge of the canopy; append nothing in the
 # important open sky, no silhouette in screen space is ever fed to the renderer.
 originals=[o for o in d['objects']if o.get('instance')=='geo-coast-leaves' and o['position'][1]>10.5 and min(o['size'])>1.15]
 for k in range(20):
  o=r.choice(originals);x,y,z=o['position'];s=o['size'];w=r.uniform(.51,.79);b.obj('geo-inner-oak-leaves',(x+r.uniform(-.32,.32)*s[0],y-.24*s[1],z+r.uniform(-.22,.22)*s[2]),(s[0]*w,s[1]*w,s[2]*w),r.random()*6,'coast-inner-bough-%d'%k)
 # Handful of real woody bushes soften the earth's hard rim to the water.
 cluster=[(-.02,.642),(.137,.665),(.218,.664),(.423,.675),(.468,.683),(.71,.7),(.78,.68),(.88,.66),(.96,.628),(1.035,.62)]
 for k,(u,v) in enumerate(cluster):
  v=max(crest(u)+.002,v)
  if abs(u-path(v))<.06:continue
  p=floor0(u,v);scale=r.uniform(.8,1.4)
  for h in range(3):
   b.obj('geo-shadowed-oak-leaves',add(p,(r.uniform(-.7,.7),r.uniform(.22,.47),r.uniform(-.6,.6))),(1.46*scale,.91*scale,1.2*scale),r.random()*6,'coast-crest-bush-%d-%d'%(k,h))
 # Tufted grassy fringe, with no repeated flower strip: irregular plant colonies alternating
 # uncut fescue, long blades, corn marigolds and loose white meadow daisies.
 accepted=0
 for k in range(640):
  if accepted>=100:break
  u=r.uniform(-.04,1.06);v=r.uniform(.64,1.06);dist=abs(u-path(v));w=.039+.118*max(0,v-.63)
  if v<crest(u)+.002 or dist<w+.014:continue
  colony=.5+.22*sin(28*u+9*v)+.2*cos(31*v-10*u)+.13*sin(18*u-14*v)
  if r.random()>.32+.69*colony:continue
  kind=r.choices(['geo-sm-fescue','geo-sm-long-verge','geo-wild-daisies','geo-sm-calendula'],weights=[.41,.30,.23 if colony>.40 else .09,.06])[0]
  p=floor0(u,v); size=r.uniform(.68,1.26)*(1.12 if v>.89 else .92)
  if kind=='geo-wild-daisies':s=(1.28*size,1.22*size,1.28*size);dy=.03*size
  elif kind=='geo-sm-calendula':s=(1.22*size,1.13*size,1.18*size);dy=.12*size
  else:s=(1.29*size,.92*size,1.2*size);dy=.13*size
  b.obj(kind,add(p,(0,dy,0)),s,r.random()*6,'coast-botanic-meadow-%d'%k);accepted+=1
 # A shaft of reflected Mediterranean daylight is physical local irradiance. Existing contact
 # and moving shadow maps remain primary, and this broad fill is bounded to the meadow, not a decal.
 mid=floor0(.50,.76);d['lights']['local_lights'].append({'position':rounded(add(mid,(-.48,2.7,1.24))),'color':[1.,.943,.77],'radius':7.4,'power':7.8,'softness':3.76})
 return d
if __name__=='__main__':
 a,o=map(Path,sys.argv[1:3]);o.write_text(json.dumps(author(json.loads(a.read_bytes())),ensure_ascii=False,separators=(',',':')))
