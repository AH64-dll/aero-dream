"""Rounded two-story hotel with actual recessed suites, lit balcony, deep blue facade glazing,
oceanfront streamlined towers, and an elevated train. Asset geometry is authored independently.
"""
from geometry_kit import *
from pathlib import Path
import sys,json
def author(d):
 # Secondary waterfront town uses compact variations of the seat's related seaside architecture.
 # Unlike the old B16 tower meshes, each has a distinct stepped massing and a pale masonry envelope.
 skyline={v["id"]:v for v in json.loads((Path(__file__).parent/"coastal-secondary.json").read_text())}
 d["meshes"]=[skyline.get(m["id"],m) for m in d["meshes"]]
 b=Builder(d);b.n=41000;discard={'geo-streamline-pavilion','geo-pavilion-casements','geo-covered-veranda'}
 d['objects']=[o for o in d['objects']if o.get('instance') not in discard];d['templates']=[t for t in d['templates']if t['id']not in discard];d['meshes']=[m for m in d['meshes']if 'geo-'+m['id'] not in discard]
 wall,window,trim,deck=Mesh(),Mesh(),Mesh(),Mesh();w=wall; a1=0.01
 # Floor and perimeter are in the same world as the pool. The hotel is behind the lawn, not standing in it.
 center=(-8.29,0.,-15.08);A,B=6.42,5.22
 def P(a,y,r=1):
  return(center[0]+r*A*math.copysign(abs(cos(a))**.73,cos(a)),y,center[2]+r*B*math.copysign(abs(sin(a))**.78,sin(a)))
 def surf(m,y0,y1,r0,r1,A0,A1,co,cn,nu=40,nv=1):
  def fn(u,v):
   a=A0+(A1-A0)*u;rr=r0+(r1-r0)*v;return P(a,y0+v*(y1-y0),rr),mix(co,cn,v)
  m.surface(fn,nu,nv)
 # shell at staggered setbacks, with large soft corner radii gathered into the roof. No faceted cap.
 pl=(208,217,224); iv=(242,243,238);cold=(164,178,192);warm=(225,229,222)
 for y0,y1,r0,r1,co,cn in [(-.65,.18,1.03,1.03,cold,cold),(.18,.31,1.03,1.015,pl,iv),(.31,.64,1.015,.997,iv,warm),
   (3.03,3.23,1.008,1.035,cold,pl),(3.23,3.66,1.035,1.05,pl,iv),(3.66,4.41,1.05,1.065,iv,warm),
   (4.41,4.70,1.065,1.06,warm,pl),(4.70,4.82,1.06,1.029,pl,cold),
   (6.40,6.64,1.02,1.073,pl,iv),(6.64,7.34,1.073,1.083,iv,iv)]:
  surf(w,y0,y1,r0,r1,0,2*pi,co,cn,54,2)
 # Quarter-round continuous architectural cap; analytic normal from smooth curved profile.
 def cap(u,v):
  a=2*pi*u; t=v*pi/2;r=.82+.263*cos(t);return P(a,7.34+1.50*sin(t),r),mix((220,228,235),(249,249,244),sin(t))
 w.surface(cap,64,9,True)
 for lvl,(ylo,yhi,phase) in enumerate([(.61,3.07,.09),(4.77,6.42,-.11)]):
  # Angular windows are the gaps in solid walls. Front opening at 0.05..0.98 (upper)
  # rolls naturally around the rounded building. Neighbouring broad pearl spandrel stays solid.
  gaps=[(-.12+phase,1.23+phase),(1.49,1.87),(2.28,2.70),(3.10,3.60),(3.94,4.45),(4.83,5.61)]
  if lvl==0:gaps=[(-.30,1.18),(1.41,2.01),(2.45,3.06),(3.33,3.91),(4.39,4.93),(5.25,5.68)]
  lo=gaps[0][0];hi=lo+2*pi
  for j,(a,c) in enumerate(gaps):
   nxt=gaps[j+1][0] if j<len(gaps)-1 else hi
   if c<nxt:surf(w,ylo,yhi,1.028,1.028,c,nxt,pl,iv,max(5,int(11*(nxt-c))),3)
   # Deep splays leading to smoked panel instead of protruding silver casements.
   for z in (a,c):
    pts=[P(z,ylo,1.028),P(z,yhi,1.028),P(z,yhi,.948),P(z,ylo,.948)]
    trim.face(*pts,c=(160,180,192))
   steps=max(2,math.ceil((c-a)*6))
   for k in range(steps):
    s,t=a+(c-a)*k/steps,a+(c-a)*(k+1)/steps
    surf(window,ylo+.045,yhi-.04,.950,.95,s,t,(42,64,85),(72,94,107),2,2)
    surf(trim,ylo,ylo+.036,1.027,.951,s,t,(182,209,220),(118,151,171),2)
    surf(trim,yhi-.031,yhi,.951,1.026,s,t,(91,114,129),(182,203,209),2)
    A0=P(s,ylo,.951);A1=P(s,yhi,.951);trim.rod(A0,A1,.021,.024,(148,174,181),5)
   if lvl==1 and j<2:
    # Float the safety rail and visible glass edge clear of the wall, with stand-off posts.
    pp=[P(a+(c-a)*j/18,ylo+.45,1.066)for j in range(19)]
    for k in range(18):trim.rod(pp[k],pp[k+1],.027,.027,(202,223,230),5)
    for k in (0,6,12,18):trim.rod(P(a+(c-a)*k/18,ylo,1.066),pp[k],.017,.017,(151,180,191),5)
 # Abutting deck, under supports and planted parapet organically make silhouette join the turf.
 for pp in [(center[0]-2.9,-.08,center[2]+1.21),(center[0]+.60,-.08,center[2]+2.03)]:
  deck.box(pp,(10.3,.32,7.8),(157,172,124))
 b.mesh('coastal-hotel-shell',wall,'pearl','pearlescent');b.mesh('coastal-hotel-suites',window,'pearl','matte');b.mesh('coastal-hotel-balconies',trim,'pearl','matte');b.mesh('coastal-hotel-terrace',deck,'pearl','grass')
 for n in ('coastal-hotel-shell','coastal-hotel-suites','coastal-hotel-balconies','coastal-hotel-terrace'):b.put(n)
 for t in d['templates']:
  if t['id']=='geo-coastal-hotel-shell':t.update(surface_roughness=.32,tint_srgb=[235,238,248])
  if t['id']=='geo-coastal-hotel-suites':t.update(surface_roughness=.33,tint_srgb=[225,235,246])
 # Break up the prior skyline of similar cylindrical metal towers. Lower inherited highrise clutter; 
 # the three architecturally distinct glazed towers below are entire models of individually separated floors.
 for o in d['objects']:
  if not o.get('instance','').startswith('geo-seafront-block'):continue
  s=o['size'];r=.37+.19*(.5+.5*sin(o['position'][0]*17.4+o['position'][2]*6.2));o['position'][1]-=.5*s[1]*(1-r);s[1]*=r
 city=Mesh();N=14
 # Continuous geometry at cylindrical shell corners, not a stack of cutout shapes.
 def girth(u,y,r=1):
  a=2*pi*u;return (.50*r*math.copysign(abs(cos(a))**.72,cos(a)),y,.46*r*math.copysign(abs(sin(a))**.72,sin(a)))
 for j in range(N):
  floor=j*.92/N;ceil=(j+1)*.92/N
  for y0,y1,r0,r1,c0,c1 in [(floor,floor+.010,1.009,1.016,(192,205,220),(235,241,242)),(floor+.010,floor+.017,1.016,.974,(235,241,242),(181,194,209)),(floor+.017,ceil-.007,.975,.977,(67,88,110),(110,129,149)),(ceil-.007,ceil,.977,1.009,(125,148,169),(206,221,232))]:
   def tier(u,v):
    y=y0+(y1-y0)*v;r=(r0+(r1-r0)*v)*(1-.048*y)
    return girth(u,y,r),mix(c0,c1,v)
   city.surface(tier,20,1,True)
 def crown(u,v):
  ang=pi*v*.49;rad=(.969-.011*sin(ang))*cos(ang);return girth(u,.92+.081*sin(ang),rad),mix((231,236,240),(255,251,246),sin(ang))
 city.surface(crown,24,6,True);b.mesh('seaside-streamline-tower',city,'pearl','matte')
 for u,v,top,width,D in [(.372,.392,.206,.070,36.),(.524,.384,.183,.078,39.),(.683,.370,.238,.096,42.),(.438,.377,.275,.055,49.),(.601,.36,.29,.047,53.)]:
  bot=b.sight(u,v,D);hh=(v-top)*2*D*math.tan(math.radians(d['camera']['fov']/2));ww=width*2*D*math.tan(math.radians(d['camera']['fov']/2));b.put('seaside-streamline-tower',bot,(ww,hh,ww*.89),.13 if u<.5 else -.17)
 # Elevated seaside monorail and the actual train above low pagodas. Deep steel slab and concrete piers are real solids.
 viaduct=Mesh();a=.754;right_limit=1.07
 def railpt(t):return b.sight(a+(right_limit-a)*t,.348+.074*t,38.-11*t)
 pp=[railpt(i/18)for i in range(19)]
 band(viaduct,pp,[(-.43,-.32),(-.47,-.18),(-.48,0),(-.4,.041),(.41,.04),(.47,-.02),(.47,-.17),(.38,-.32)],(209,222,224))
 for j in (1,7,13,18):
  x,y,z=pp[j];viaduct.rod((x,-3.4,z),(x,y-.2,z),.22,.16,(182,201,207),8)
 b.mesh('shoreline-elevated-guideway',viaduct);b.put('shoreline-elevated-guideway')
 # Preserve authored real train shape and tint, while using physically contiguous car spacing on the new track.
 oo=[o for o in d['objects']if o.get('instance')=='geo-harbor-tram']
 if oo:
  start,end=railpt(.035),railpt(.86);v=sub(end,start);lng=math.hypot(v[0],v[2]);ang=math.atan2(v[0],v[2])
  for i,o in enumerate(oo):
   p=railpt(.04+.19*i);o['position']=rounded(add(p,(0,.37,0)));o['size']=rounded((lng*.204,lng*.18,lng*.222));o['rotation']=yaw(ang)
 return d
if __name__=='__main__':
 a,o=map(Path,sys.argv[1:3]);o.write_text(json.dumps(author(json.loads(a.read_bytes())),ensure_ascii=False,separators=(',',':')))
