#!/usr/bin/env python3
"""Hand-modeled five-shot environments (3D only, reference footage never sampled)."""
from geometry_kit import *
from canopy import crown as tuft
import courtyard_gardens
from aquarium_detail import package as aq_detail
from concourses import apply as concourses,gardens,bonsai
from architectural_finish import vending_and_banks,interior,foreground_daisies,atrium_shell,orient_kiosk,roof_details,curved_bench,station_structure,stream_span,verge_plants
from pathlib import Path
import json,sys
def store_bay(seed):
 rr=random.Random(seed);m=Mesh()
 m.box((0,-.03,0),(2.51,.10,1.56),(178,178,179));m.box((0,1.49,0),(2.51,.16,1.58),(220,221,224));m.box((0,.7,-.71),(2.52,1.5,.08),rr.choice([(139,114,103),(116,120,125),(157,132,109)]))
 for x in [-1.18,1.18]:m.box((x,.72,-.21),(.13,1.61,1.38),(164,179,187))
 for x in [-.66,-.1,.62]:
  m.box((x,.15,.28),(.42,.30,.38),rr.choice([(145,119,89),(107,108,104),(131,103,76)]))
  for y in [.23,.54,.89]:
   m.box((x,y,-.46),(.51,.033,.22),(194,177,143))
   for j in range(3):m.box((x+.12*(j-1),y+.084,-.45),(.055,rr.uniform(.09,.17),.082),rr.choice([(235,163,94),(129,153,112),(225,218,174),(142,77,56)]))
 for x in [-1,.23,1]:m.box((x,.72,.4),(.029,1.35,.032),(128,154,163))
 for x in [-.81,.14,.84]:m.box((x,1.395,-.13),(.32,.02,.081),(253,246,211))
 return m
def station(b):
 for o in b.d['objects']:
  if o['id']=='roof-glass-0':
   o['position'][0]=.63;o['position'][2]=(-3.83-7.28)/2;o['size'][0]=2.49;o['size'][2]=7.28-3.83
  elif o['id']=='roof-glass-1':o['position'][0]-=.18;o['size'][0]*=.89
 for o in b.d['objects']:
  k=o['id']
  if k in ['pillar-0-0','pillar-0-1','white-rib-0','pillar-shadow-0-0','pillar-shadow-0-1']:o['position'][2]-=1.2
  if k.startswith('pillar-')and not k.startswith('pillar-shadow'):o['size'][0]*=1.34;o['size'][2]*=1.3
  elif k.startswith('white-rib'):o['size'][1]*=1.1;o['size'][2]*=1.2
 for t in b.d['templates']:
  if t['mesh']in ('span','meadow','train-nose'):t['mesh']+='-refined'
 b.mesh('wild-border',flora(37));b.mesh('laurel',tuft(111))
 for o in list(b.d['objects']):
  x,y,z=o['position']
  if o['id'].startswith('flowers-'):
   o['size'][0]*=1.35;b.put('wild-border',(x,.023,z),(.32,.73,1.06),.08*sin(z))
  if o['id'].startswith('west-shrub'):o['instance']=b.known['laurel'][2];o['size']=[v*1.4 for v in o['size']]
 m=Mesh()
 for o in b.d['objects']:
  if not o['id'].startswith('roof-glass'):continue
  x,y,z=o['position'];w,h,L=o['size']
  for i in range(1,7):
   a=pi*i/7;pt=(x+w*.503*cos(a),y+h*(sin(a)-.5),z);m.rod(add(pt,(0,0,-L/2)),add(pt,(0,0,L/2)),.0077,.0077,(170,190,208),4)
  for frac in [-.03]:
   prev=None
   for i in range(17):
    a=pi*i/16;pt=(x+w*.503*cos(a),y+h*(sin(a)-.5),z+L*frac)
    if prev:m.rod(prev,pt,.009,.009,(165,185,204),4)
    prev=pt
 b.mesh('vault-sash',m);b.put('vault-sash')
 m=Mesh()
 for j in range(3):
  for i in range(7):
   x=-1.415+i*.060;y=1.006+j*.271;z=-2.298+(x+1.20)*.2;m.box((x,y,z),(.043,.012,.009),(231,218,177));m.box((x,y-.022,z+.002),(.025,.009,.013),(50,77,90))
 m.box((-1.03,.585,-2.291),(.062,.148,.027),(67,88,97));m.box((-1.03,.619,-2.27),(.041,.014,.009),(26,33,35))
 b.mesh('vendor-detail',m);b.put('vendor-detail');vending_and_banks(b);orient_kiosk(b);station_structure(b);verge_plants(b)
def atrium(b):
 b.cut('atrium-far-wall','atrium-side','far-gallery','side-gallery','at-store','at-garde','at-side','roof-atrium','white-meandering','dome-','pod-','green-island','atrium-tree-','island-stepping')
 for j in range(3):b.mesh('shop'+str(j),store_bay(40+j))
 b.mesh('atr-leaves',tuft(234));b.mesh('flower-islets',flora(18));gallery=Mesh();rib=Mesh()
 cx,cz=0,-6.5;rx,rz=13.5,14.6
 for lev in range(3):
  y=.36+lev*2.32
  path=[(cx+rx*cos(k*pi/36),y,cz+rz*sin(k*pi/36))for k in range(72)]
  band(gallery,path,[(-1.72,-.18),(-1.78,.06),(-1.65,.16),(-.50,.16),(.62,.24),(.90,.40),(1.0,.35),(.98,-.07),(.76,-.23),(-.84,-.25)],(212,218,226),True)
  guard=[(cx+(rx-.77)*cos(k*pi/36),y+.65,cz+(rz-.77)*sin(k*pi/36))for k in range(72)]
  band(gallery,guard,[(-.042,-.03),(-.042,.015),(0,.035),(.042,.015),(.042,-.03)],(181,195,211),True)
  for k in range(32):
   a=2*pi*(k+.1)/32;px=cx+(rx+.8)*cos(a);pz=cz+(rz+.8)*sin(a)
   if pz>4 and abs(px-b.d['camera']['eye'][0])<10:continue
   b.put('shop'+str((lev+k)%3),(px,y+.21,pz),(1.03+.12*sin(k),1.22,1.15),math.atan2(-cos(a),-sin(a)))
   if k%2==0:b.prim('tube','ceramic',(cx+(rx+.41)*cos(a),y+1.20,cz+(rz+.41)*sin(a)),(.27,2.52,.3))
 b.mesh('round-gallery',gallery);b.put('round-gallery')
 b.prim('dome-refined','glass',(cx,9.9,cz),(31,6.4,34),'glass')
 for j in range(20):
  a=pi*j/10;prev=None
  for k in range(16):
   th=k*pi/32;pt=(cx+15.6*cos(th)*cos(a),7.1+6.15*sin(th),cz+17*cos(th)*sin(a))
   if prev:rib.rod(prev,pt,.028 if j%3 else .072,.028 if j%3 else .072,(149,175,198),4)
   prev=pt
 for j in range(1,5):
  th=j*pi/12;path=[(cx+15.6*cos(th)*cos(k*pi/36),7.1+6.15*sin(th),cz+17*cos(th)*sin(k*pi/36))for k in range(72)];band(rib,path,[(-.025,0),(0,.022),(.025,0),(0,-.022)],(158,180,200),True)
 b.mesh('roof-lattice',rib);b.put('roof-lattice')
 pod_start=len(b.d['objects']);pc=b.floor(.33,.602,.18);cam=b.d['camera']['eye'];dist=math.dist(pc,cam);W=dist*.515
 b.prim('sphere','ceramic',pc,(W*1.11,.64,W*.86))
 b.prim('tube','navy',add(pc,(0,.30,0)),(W*.84,.18,W*.69));b.prim('tube','sand',add(pc,(0,.43,0)),(W*.8,.10,W*.67))
 orient=math.atan2(cam[0]-pc[0],cam[2]-pc[2]);pod=Mesh()
 for k in range(33):
  a=math.radians(54+k*252/33);aa=a+math.radians(252/33);x=W*.405*sin(a);z=W*.33*cos(a);xx=W*.405*sin(aa);zz=W*.33*cos(aa)
  tint=(157,169,184)if k%3 else(221,220,207);pod.face((x,.38,z),(xx,.38,zz),(xx,1.83,zz),(x,1.83,z),c=tint,n=(-sin(a),.02,-cos(a)))
  if k%4==0:pod.rod((x,.38,z),(x,1.83,z),.052,.047,(72,97,115))
 b.mesh('pod-interior',pod);b.put('pod-interior',pc,a=orient)
 # Massive domed shell: a rounded continuous opaque back and crowned glazing surrounds a real open pocket.
 glassroof=Mesh();transom=Mesh();edge=Mesh();full=2*pi
 # Main curved cap has baked per-vertex cobalt/glass/sky variation, but never contains source-image texels.
 def shell(u,v):
  a=u*full;th=.025+v*(pi/2-.025);dy=sin(th);rr=cos(th)
  pos=(W*.459*rr*sin(a),1.71+W*.373*dy,W*.358*rr*cos(a))
  f=.5+.5*sin(6.3*a+2.15*sin(th*7.1));val=math.exp(-((th-.69)/.24)**2)*(.57+.32*f)
  col=mix((35,73,131),(91,143,193),.30+dy*.38+.30*f);col=mix(col,(194,220,236),val*.86);return pos,col
 glassroof.surface(shell,64,12,True)
 b.mesh('sapphire-shell',glassroof,'pearl','matte');b.put('sapphire-shell',pc,a=orient)
 # Thin physically offset dielectric outer shell and cobalt body. The inner wall establishes thickness; both reusable material models.
 b.d['templates'].append(dict(id='glass-sapphire-outer',mesh='custom:sapphire-shell',material='glass',finish='low-e-glass'))
 cc,rad,tt=b.known['sapphire-shell'];b.known['sapphire-outer']=(cc,rad,'glass-sapphire-outer');b.put('sapphire-outer',add(pc,(0,.012,0)),(1.012,1.009,1.012),orient)

 def lower(u,v):
  aa=34+.5*(1-cos(v*pi))*9;a=math.radians(aa+u*(360-2*aa));R=.76+.24*sin(v*pi*.53)**.78+.033*sin(v*pi)
  col=mix((47,85,96),(87,125,141),v);return (W*.462*R*sin(a),.30+1.46*v,W*.365*R*cos(a)),col
 transom.surface(lower,54,8);b.mesh('sapphire-sides',transom,'pearl','metal');b.put('sapphire-sides',pc,a=orient)
 cc,rad,tt=b.known['sapphire-sides'];b.d['templates'].append(dict(id='glass-sapphire-skirt',mesh='custom:sapphire-sides',material='glass',finish='low-e-glass'));b.known['lower-wing']=(cc,rad,'glass-sapphire-skirt');b.put('lower-wing',add(pc,(0,.006,0)),(1.022,1.007,1.024),orient)
 for jj in range(6):
  a=jj*2*pi/6;prev=None
  for kk in range(15):
   q,c=shell(a/full,kk/14);q=add(q,(.012*sin(a),.018,.012*cos(a)))
   if prev:edge.rod(prev,q,.012,.009,(92,120,151),5)
   prev=q
 for u in [0.,1.]:
  pp=[lower(u,t/12)[0]for t in range(13)]
  for j in range(12):edge.rod(pp[j],pp[j+1],.046,.046,(73,103,110),7)
 b.mesh('pod-shell-seams',edge);b.put('pod-shell-seams',pc,a=orient)
 interior(b,pc,W,orient)
 newbase=b.floor(.33,.571,.18);f=unit(sub(b.d['camera']['target'],cam));sc=dot(sub(newbase,cam),f)/dot(sub(pc,cam),f)
 for o in b.d['objects'][pod_start:]:
  if o['instance']=='geo-clerestory-bands':continue
  o['position']=rounded(add(newbase,mul(sub(o['position'],pc),sc)));o['size']=rounded(mul(o['size'],sc))
 stream_span(b)
 for j,(u,v,w,z,ht) in enumerate([(-.03,.87,2.5,4.2,0),(.99,.93,2.4,3.0,0),(.92,.65,3.25,3.1,2.62),(.99,.55,3.3,3,2.3),(.78,.48,2.8,2.16,2.65),(.155,.53,3.45,2.8,2.95),(.02,.60,2.5,2,1.6),(.62,.49,1.9,2.7,1.7)]):
  p=b.floor(u,v,.12)
  if ht and abs(p[2]+6)>14:p=b.sight(u,v,17.6);p=(p[0],.11,p[2])
  if ht:ht*=1.46;w*=1.30;z*=1.18
  b.prim('sphere','grass',p,(w,.63,z),'grass')
  if ht:
   b.prim('tube','bark',add(p,(0,ht*.41,0)),(.15,ht*.82,.16),'fur')
   for k in range(12):
    a=k*2.4;rad=w*.26*(.3+.7*sin(pi*k/15));rel=(rad*cos(a),ht*(.40+.044*k),rad*sin(a));b.put('atr-leaves',add(p,rel),(w*(.30 if k<8 else .23),ht*.22,z*.28),a)
  else:
   b.put('flower-islets',add(p,(0,.30,0)),(.59,.56,.9),j*.31)
   for k in range(5):
    a=.23+k*1.03;b.prim('sphere','pearl',add(p,(.38*w*cos(a),.30,.28*z*sin(a))),(.43,.097,.32))
 atrium_shell(b);concourses(b);gardens(b);bonsai(b);courtyard_gardens.atrium(b);courtyard_gardens.vault(b)
def aquarium(b):
 # Rounded portal walls and complete return jambs replace disconnected rectangular ceiling slabs. 
 b.cut('left-full-wall','left-rounded-cap','left-rounded-base','portal-','window-post','window-bar','back-outside-view-','roof-long-panel','roof-long-light','roof-point','ceiling-seam-seal','step-disc','gallery-porcelain-path')
 m=Mesh();join=Mesh();pos=[-0.73,2.0,-12.15];hx,hy,r=3.30,2.03,.93
 def rounded_loop(w,h,rad):
  pts=[]
  for cx,cy,deg in [(w-rad,h-rad,0),(-w+rad,h-rad,90),(-w+rad,-h+rad,180),(w-rad,-h+rad,270)]:
   for j in range(9):
    a=math.radians(deg+j*90/8);pts.append((cx+rad*cos(a),cy+rad*sin(a)))
  return pts
 # Long inner portal arches with continuous curved normal through side-to-ceiling junctions.
 for xoff,z,sc in [(0,-12.5,1),(-.13,1.05,1.09)]:
  lp=rounded_loop(hx*sc,hy*sc,r*sc)
  for j,(x,y)in enumerate(lp):
   xx,yy=lp[(j+1)%len(lp)];vx=xx-x;vy=yy-y;L=math.hypot(vx,vy)or 1;nx,ny=vy/L,-vx/L;cx=pos[0]+xoff;cy=1.93
   # front arch only over left third and crown, so full right tank remains visible.
   if z>0 and (x>.5 or y<-.4):continue
   outer=.30 if z<0 else .31;wd=.40 if z<0 else .58
   a=(cx+x,cy+y,z);c=(cx+xx,cy+yy,z);q=(cx+xx+nx*outer,cy+yy+ny*outer,z);p=(cx+x+nx*outer,cy+y+ny*outer,z)
   m.face(a,c,q,p,c=(222,223,227));m.face(add(a,(0,0,-wd)),add(c,(0,0,-wd)),c,a,c=(195,213,221),n=(-nx,-ny,0))
 b.mesh('portal-arches',m);b.put('portal-arches')
 b.prim('box','glass',(pos[0],1.96,-12.86),(6.56,3.84,.035),'glass')
 for u in [-1.99,0,1.99]:b.prim('tube','chrome',(pos[0]+u,1.97,-12.80),(.068,3.86,.068),'metal')
 for y in [1.39,2.49]:b.prim('box','chrome',(pos[0],y,-12.79),(6.52,.053,.05),'metal')
 # Far water, distant cove, populated harbor and a small real boat visible through the port.
 b.prim('box','teal',(-1,-.05,-28),(30,.10,25),'caustic')
 for j in range(5):b.prim('sphere','ridge',(-9-j*1.8,-.41,-24-j*.3),(7.3,2.8,5.6),'grass')
 b.prim('bevel','pearl',(3.0,.38,-17.50),(1.27,.57,3.3));b.prim('bevel','navy',(3.0,.71,-17.62),(.86,.43,1.32));b.prim('bevel','white',(3.0,.93,-17.68),(1.03,.10,1.40))
 # Smooth porcelain roof and long rounded transverse coves. Model actual glass ceiling panel and downlight cans.
 b.prim('bevel','ceramic',(-1.98,4.45,-4.72),(3.98,.50,18.75))
 b.prim('bevel','ceramic',(1.50,4.39,-4.72),(1.29,.47,18.75));b.prim('box','glass',(.28,4.45,-4.72),(1.56,.06,18.7),'glass')
 b.prim('bevel','ceramic',(-3.88,1.97,-4.90),(.51,4.16,18.77))
 for j in range(6):
  z=-12.13+j*2.77;b.prim('sphere','mint',(-.91,4.185,z),(.105,.029,.13),'glow');b.prim('sphere','mint',(2.01,4.13,z),(.13,.039,.15),'glow')
 # Dry floor edge, saturated via renderer reflection material, transitions diagonally across frame.
 b.prim('bevel','ceramic',(-2.66,-.08,-4.3),(2.65,.18,24.1),'metal')
 b.mesh('soft-aquarium-shrubs',tuft(927))
 for ii,(x,z)in enumerate([(-3.38,-8.2),(-3.33,.31),(3.09,-9.83),(3.16,1.83)]):
  b.prim('tube','pearl',(x,.24,z),(.65,.52,.65))
  for k in range(5):
   a=k*2.4;b.put('soft-aquarium-shrubs',(x+.12*cos(a),.58+.16*k,z+.16*sin(a)),(.36,.34,.35),a)
 # Stepping stones follow the reference cadence and screen-space sizes, some just breaking surface.
 for j,(u,v,w)in enumerate([(.60,.835,.142),(.45,.749,.074),(.48,.706,.084),(.39,.654,.056),(.40,.626,.043)]):
  p=b.floor(u,v,.125);dist=math.dist(b.d['camera']['eye'],p);dx=w*dist*1.20;b.prim('sphere','stone',p,(dx,.13,dx*.83))
 # Tank compound sweep: pale curved return, fascia, shallow sand inside barrier; keep main viewing pane intact.
 profile=Mesh();z=-13.76
 for side in [-1,1]:
  # Only back return wraps; front remains outside camera.
  prev=None
  for k in range(16):
   a=pi*k/30;p=(2.91+.78*sin(a),3.04+1.11*cos(a),z+.20*sin(a))
   if prev:profile.rod(prev,p,.22,.22,(221,225,228),12)
   prev=p
 b.mesh('tank-shell-radius',profile);b.put('tank-shell-radius');aq_detail(b)
def city(b,tag,positions,horizon=False):
 b.mesh(tag+'-tower',tower());b.mesh(tag+'-pagoda',pagoda())
 rr=random.Random(267)
 for j,(u,v,D,h,w)in enumerate(positions):
  p=b.sight(u,v,D);b.put(tag+'-tower',p,(w,h,w*rr.uniform(.85,1.12)),a=rr.random())
  b.prim('bevel','ceramic',add(p,(0,.25,0)),(w*1.16,.6,w*1.07))
def roof(b):
 b.cut('deck-foreground','deck-back','pool-white','elevated-white','rounded-bench','cropped-white','house-','pergola','railing-','pot-','green-pot','wicker-mat','distant-city','red-roof','sea-behind')
 # True pond void with curved ends. Ground meshes hide unused portions of the rectangular water solve.
 # Draw left and right banks as ribbons extending away from a rounded ribbon-shaped cutout.
 far=-8.3;near=6.9;shore=[];m=Mesh();rim=Mesh()
 for j in range(49):
  q=j/48;z=far+(near-far)*q;cc=-4.37+.385*(z+7.6);width=1.16+.48*min(1,(z-far)*.22)
  edge=min(z-far,near-z);w=width*sqrt(max(0,1-(max(0,1-edge/.95))**2));shore.append((z,cc-w,cc+w))
 for side in [-1,1]:
  path=[]
  for j,(z,l,r) in enumerate(shore):
   x=l if side<0 else r;path.append((x,.10,z))
   if j:
    zz,ll,rr=shore[j-1];xp=ll if side<0 else rr;ox=-10.5 if side<0 else 8.1
    # Two broad horticultural variations in the lawn, independent of lighting; leave the center clear.
    def lawn(u,v):
     return mix((126,168,65),(90,141,66),min(1,.56*math.exp(-((u-.4)/2.)**2-((v+4.4)/1.4)**2)+.36*math.exp(-((u+4)/1.8)**2-((v-.4)/.95)**2)+.10*(1+sin(v*.94+u*.27))))
    for j1 in range(3):
     f=j1/3;g=(j1+1)/3;ps=[(ox+(xp-ox)*f,.065,zz),(ox+(xp-ox)*g,.065,zz),(ox+(x-ox)*g,.065,z),(ox+(x-ox)*f,.065,z)]
     ids=[m.v(q,(0,1,0),lawn(q[0],q[2]))for q in ps];m.quad(*ids)
  band(rim,path,[(-.105,-.07),(-.124,-.016),(-.105,.066),(-.06,.096),(.047,.10),(.098,.066),(.115,-.01),(.10,-.063)],(232,231,222))
 m.box((-.9,-.06,far-1.03),(19.1,.24,2.06),(132,180,56));b.mesh('planted-roof',m,'pearl','grass');b.put('planted-roof')
 b.mesh('pool-ceramic-lip',rim);b.put('pool-ceramic-lip')
 air=b.d['environment']['atmosphere'];air['canal_bounds']=[-6.4,far,2.9,near,.033];air['canal_curve']=0
 smooth_span(b,'garden-bridge',[(.076,.648),(.290,.555),(.535,.591)],.92,.20,.15)
 # Rounded house mass with dark, recessed glazing, overhanging cream caps and narrow mullions; no giant black stickers.
 house=Mesh()
 for h1,h2,w1,w2,c,d in [(0,.34,.90,.995,(162,184,193),(231,238,236)),(.34,1.38,.69,.74,(84,124,147),(142,176,185)),(1.38,1.93,1,1,(219,232,234),(203,218,224)),(1.93,2.87,.958,.96,(92,122,143),(151,181,194)),(2.87,3.15,1,1,(206,223,231),(242,247,248)),(3.15,3.72,1,.76,(232,244,247),(247,250,251))]:
  def fn(u,v):
   a=2*pi*u;k=w1+(w2-w1)*v;sx=math.copysign(abs(cos(a))**.62,cos(a));sz=math.copysign(abs(sin(a))**.62,sin(a));return (2.75*k*sx,h1+(h2-h1)*v,2.18*k*sz),mix(c,d,v)
  house.surface(fn,44,3,True)
 for j in range(13):
  a=pi*j/6.5;x=2.69*math.copysign(abs(cos(a))**.62,cos(a));z=2.15*math.copysign(abs(sin(a))**.62,sin(a))
  for h1,h2 in [(1.98,2.86)]:house.rod((x,h1,z),(x,h2,z),.035,.035,(174,195,201),5)
 b.mesh('streamline-pavilion',house); b.put('streamline-pavilion',(-7.13,.06,-7.7),(1.25,1.51,1.22),.09)
 # True balustrade and double tubular handrails across back/right diagonal, not rotated screen billboards.
 p0=b.floor(.23,.421,.065);p1=b.floor(1.17,.587,.065)
 rails=Mesh()
 for j in range(9):
  p=mix(p0,p1,j/8);rails.rod(p,add(p,(0,.92,0)),.044,.044,(178,195,204),7)
  if j:
   q=mix(p0,p1,(j-1)/8);rails.rod(add(p,(0,.91,0)),add(q,(0,.91,0)),.044,.044,(224,237,239),8)
   dv=sub(p,q);b.prim('box','aqua',add(mix(p,q,.5),(0,.48,0)),(.047,.70,math.hypot(dv[0],dv[2])),'glass',math.atan2(dv[0],dv[2]))
 b.mesh('rail-profiles',rails);b.put('rail-profiles')
 # Blue morning-glory lattice: separate crossed slats, individual petalled flowers and vine groups.
 b.mesh('roof-leaves',tuft(99));lattice=Mesh();blossom=Mesh();rr=random.Random(99)
 for side in [-1,1]:
  for j in range(5):
   x=-.56+.28*j;lo=max(0,(-.6-x)/(side*.5))if side>0 else max(0,(.6-x)/(side*.5));hi=min(1.85,(.6-x)/.5)if side>0 else min(1.85,(x+.6)/.5)
   if hi>lo:lattice.rod((x+side*.5*lo,lo,0),(x+side*.5*hi,hi,0),.020,.020,(131,112,71),5)
 for j in range(50):
  x,y=rr.uniform(-.54,.54),rr.uniform(.10,1.56);r=rr.uniform(.024,.052);a=rr.random()*5;c=rr.choice([(85,91,211),(110,131,233),(171,167,244)]);n=(0,.18,1);ctr=blossom.v((x,y,.056),n,(240,222,112));ring=[]
  for k in range(10):
   th=a+pi*k/5;R=r*(1 if k%2==0 else .62);ring.append(blossom.v((x+R*cos(th),y+R*sin(th),.061),n,c))
  for k in range(10):blossom.ix.extend((ctr,ring[k],ring[(k+1)%10]))
 b.mesh('trellis-frame',lattice);b.mesh('morning-glories',blossom);p=b.floor(.574,.565,.066);b.put('trellis-frame',p,(1.17,1.07,1));b.put('morning-glories',add(p,(0,0,.18)),(1.17,1.07,1))
 for k in range(10):b.put('roof-leaves',add(p,(.33*sin(k*2.4),.22+.10*k,.03)),(.37,.32,.20),k*.2)
 for u,v,h in [(-.014,.643,2.17),(.332,.451,1.32),(.96,.80,.83)]:
  p=b.floor(u,v,.065);b.prim('tube','olive',add(p,(0,.18,0)),(.59,.37,.56));b.prim('tube','bark',add(p,(0,.38+h*.3,0)),(.07,h*.64,.08))
  for k in range(7):b.put('roof-leaves',add(p,(.18*cos(k*2.4),.35+h*(.3+.095*k),.22*sin(k*2.4))),(.35,.35,.35),k)
 p=b.floor(.833,.636,.16);b.prim('bevel','pearl',p,(1.73,.29,.76),a=-.34)
 # Woven fiber mat and binding at the dog, on the upper ground surface.
 p=(-3.45,.083,.84);b.prim('bevel','sand',p,(1.36,.023,1.02),a=.10);m=Mesh()
 # A real continuous straw base with shallow plaited relief (deep crossed rods shadow into a black grid).
 def woven(u,v):
  warp=.5+.5*cos(2*pi*(u*12+.20*sin(pi*v*6)));weft=.5+.5*cos(2*pi*(v*6+.10*sin(pi*u*7)))
  t=.52*warp+.38*weft+.10*sin((u+v)*18)
  return ((u-.5)*1.334,.0011*(warp+.45*weft),(v-.5)*1.014),mix((217,178,107),(249,224,159),t)
 m.surface(woven,26,14)
 for x in (-.663,.663):m.box((x,-.007,0),(.012,.014,1.020),(177,143,96))
 for z0 in (-.506,.506):m.box((0,-.007,z0),(1.334,.014,.014),(177,143,96))
 b.mesh('woven-mat',m);b.put('woven-mat',add(p,(0,.017,0)),a=.1)
 towers=[]
 for u,v,D,h,w in [(.375,.40,22,6,2.14),(.52,.409,24,7.6,2.65),(.67,.404,25,5.9,2.76),(.438,.398,30,4.2,1.93),(.605,.397,33,4.8,2.15),(.315,.408,27,2.8,1.55),(.73,.408,23,2.6,1.7)]:
  towers.append((u,v,D,h,w))
 city(b,'roof',towers)
 for j in range(18):
  rr=random.Random(312+j);u=rr.uniform(.28,1.07);p=b.sight(u,rr.uniform(.382,.442),rr.uniform(23,39));b.prim('bevel','ceramic',p,(rr.uniform(.9,2),rr.uniform(.8,2.7),1.7))
  if j%3==0:b.put('roof-pagoda',add(p,(.20,.50,0)),(1.75,2.8,1.7),j*.23)
 b.prim('box','aqua',(0,-1.21,-56),(130,.07,85),'caustic')
 roof_details(b);courtyard_gardens.roof(b);courtyard_gardens.parapet(b);courtyard_gardens.porch(b)
def coast(b):
 # Slight downward pitch puts true geometric horizon into the original upper two fifths.
 c=b.d['camera'];e=c['eye'];d=unit((c['target'][0]-e[0],0,c['target'][2]-e[2]));c['target']=rounded(add(e,(d[0]*44,-44*math.tan(math.radians(7.3)),d[2]*44)))
 b.cut('foreground-hill','lower-hill','right-cliff','soft-path','big-elbow','left-tree-root','overlook-meadow','slope-ground','bench-','district-','white-islands','strait-pagoda','trans-bay-rail','bridge-support','bridge-cap','yacht-')
 b.mesh('coast-leaves',tuft(41));b.mesh('coastal-flowers',flora(224));b.mesh('cliff-grass',flora(207,False))
 def crest(u):return .642+.070*u+.045*sin(4.6*u)-.031*cos(2*pi*u)+.012*sin(22*u)
 def sh(u,v):return 5.35+.48*sin(4.2*u)+.37*cos(10.2*u+v*1.8)-.43*(v-.65)
 def py(u,v):return b.floor(u,v,sh(u,v))
 def path(v):return .36+.29*math.exp(-((v-.70)/.065)**2)-.08*max(0,(v-.83))*5+.052*sin((v-.69)*6)
 def center(z):return 9e7
 def terrain(xg,vg):
  u=-.31+1.62*xg;top=crest(u);v=top+(1.27-top)*vg;pc=abs(u-path(v));w=.058+(v-.63)*.17;blend=max(0,min(1,(pc-w)*31))
  pos=py(u,v);x,_,z=pos
  dirt=(181+9*sin(z*4.1+x),151+5*cos(x*5+z),109)
  patch=.91+.15*sin(x*.58)*cos(z*1.27)+.07*cos(x*4.4+z)
  grass=mul((83,132,47),patch)
  shade=1-.22*math.exp(-((v-.83)/.1)**2)*max(0,1-u*1.4)
  return pos,mul(mix(dirt,grass,blend),shade)
 land=Mesh();land.surface(terrain,69,38);b.mesh('headland-path',land,'pearl','grass');b.put('headland-path')
 # slope sides/crest conceals the finite cliff, not a giant sphere obscuring town.
 for j in range(3):
  x=-8+9*j;None
 # Three-dimensional old tree: tapered segmented trunk, swept main forks and many multi-lobed branch-clusters.
 foot=py(.058,.653); W=math.dist(foot,e)*.40;H=W*1.28
 tree=Mesh();joints=[(0,0,0),(-.07,.30,.02),(.025,.57,0),(-.07,.78,-.04)]
 def T(p):return (p[0]*W,p[1]*H,p[2]*W)
 for j in range(3):tree.rod(T(joints[j]),T(joints[j+1]),W*(.067-j*.010),W*(.057-j*.010),(82,80-j*4,54),11)
 rr=random.Random(201);clusters=[]
 for j in range(11):
  a=pi*2*j/11+.37;st=T((.01,.48+.025*(j%4),0));en=T((.36*cos(a),.72+.20*rr.random(),.36*sin(a)));tree.rod(st,en,.045*W,.017*W,(77,81,52),8)
  for k in range(3):
   a2=a+(k-1)*.72;end=add(en,T((.23*cos(a2),.07+.08*rr.random(),.23*sin(a2))));tree.rod(en,end,.024*W,.007*W,(94,93,56),6);clusters.append(end)
 b.mesh('coastal-branches',tree);b.put('coastal-branches',foot)
 for j in range(8):
  a=2*pi*j/8;pt=add(foot,(W*(.14+.40*cos(a)),H*(.56+.11*(j%4)/3),W*.26*sin(a)))
  b.put('coast-leaves',pt,(W*.33,H*.135,W*.31),j*1.74)
 for j,point in enumerate(clusters):b.put('coast-leaves',add(foot,point),(W*.44,H*.20,W*.36),j*2.399)
 # The authored sun shaft is a geometric opening, not a bright spot baked into the ground.
 # Prune four/five overlapping interlocking sprays, preserving the old canopy outline from the hero camera.
 sun=(.405,-.492,.777);patch=py(.48,.74)
 for o in b.d['objects']:
  if o.get('instance')!='geo-coast-leaves' or o['size'][0]<2:continue
  pos=o['position'];t=(pos[1]-patch[1])/sun[1];axis=add(patch,mul(sun,t));d=math.hypot(pos[0]-axis[0],pos[2]-axis[2]);rr=.5*o['size'][0]
  if d<rr+1.5 and d>.01:
   boost=max(0,min(1,(rr+1.5-d)/2.7));q=.98-.42*boost
   o['size']=rounded((o['size'][0]*q,o['size'][1]*(.98-.13*boost),o['size'][2]*q))
   o['position']=rounded((pos[0]+(pos[0]-axis[0])*.53*boost/d,pos[1]+.13*boost,pos[2]+(pos[2]-axis[2])*.53*boost/d))
 foreground_daisies(b,py)
 for j in range(127):
  rr=random.Random(1349+j);u=rr.uniform(-.07,1.09);v=rr.uniform(.64,1.10);p=py(u,v)
  if v<crest(u)+.003 or abs(u-path(v)) <.064+(v-.63)*.19:continue
  dis=math.dist(p,e);sc=.40+.018*dis;b.put('cliff-grass',add(p,(0,.0,0)),(sc,1.10,sc),rr.random()*6)
  if j%2==0:b.put('coastal-flowers',add(p,(0,.01,0)),(sc*.72,1.15,sc*.78),rr.random()*6)
 for j in range(37):
  rr=random.Random(38+j);u=rr.uniform(-.08,1.08);v=rr.uniform(crest(u)+.003,.91);p=py(u,v)
  if abs(u-path(v))<.13:continue
  sc=rr.uniform(.37,.70);b.put('coast-leaves',add(p,(0,.22,0)),(sc,sc*.70,sc*.68),j)
 # Curved concrete bench, pale rear shell, arm free like reference. Bench sits on actual graded support.
 p=py(.289,.778);sc=math.dist(e,p)*.135;bb=Mesh()
 for u in [-.83,.83]:bb.box((u,.29,0),(.15,.56,.50),(191,203,200))
 bb.box((0,.53,0),(1.9,.14,.66),(222,234,228));bb.box((0,.87,-.238),(1.86,.55,.16),(206,223,218))
 curved_bench(b,p,sc)
 # A real pair of coastal cities, matching landmarks in the camera while preserving metric scale & parallax.
 towns=[];rr=random.Random(712)
 for side in [0,1]:
  for j in range(24):
   u=rr.uniform(.065,.414) if not side else rr.uniform(.63,1.04);v=rr.uniform(.536,.595)if not side else rr.uniform(.61,.66)
   p=b.floor(u,v,-.22);D=dot(sub(p,e),unit(sub(b.d['camera']['target'],e)));h=D*(rr.uniform(.053,.174)if not side else rr.uniform(.035,.108));w=D*rr.uniform(.022,.053);towns.append((u,v,D,h,w))
 city(b,'strait',towns)
 # Stone sea-walls are continuous 3D headlands, not one floating pad for every tower.
 for idx,(umin,umax,vmid,dv) in enumerate([(-.10,.426,.551,.073),(.56,1.20,.621,.054),(.79,1.20,.464,.030)]):
  bank=Mesh();edges=[]
  for j in range(100):
   a=j*2*pi/100;r=1+.033*sin(5*a+.7)+.023*cos(9*a+.5)
   u=(umin+umax)/2+(umax-umin)/2*r*cos(a);v=vmid+dv*r*sin(a)
   edges.append(b.floor(u,v,-.27))
  cc=tuple(sum(p[k]for p in edges)/len(edges) for k in range(3));top=bank.v(add(cc,(0,.24,0)),(0,1,0),(100,143,67));rings=[]
  for scale,h,col in [(1.018,-.46,(114,151,153)),(1,0,(204,216,201)),(.959,.19,(171,187,128)),(.885,.23,(100,143,67))]:
   ids=[]
   for j,p in enumerate(edges):
    aa=j*2*pi/len(edges);q=add(mix(cc,p,scale),(0,h+.035*sin(5*aa),0));ids.append(bank.v(q,(cos(aa)*.3,1,sin(aa)*.3),mul(col,.94+.06*cos(5*aa))))
   if rings:
    for j in range(len(ids)):
     k=(j+1)%len(ids);bank.quad(rings[-1][j],rings[-1][k],ids[k],ids[j])
   rings.append(ids)
  for j in range(len(edges)):bank.ix.extend((top,rings[-1][j],rings[-1][(j+1)%len(edges)]))
  nm='rocky-headland-'+str(idx);b.mesh(nm,bank);b.put(nm)
 for i,(u,v,D,h,w) in enumerate(towns):
  p=b.sight(u,v,D);None
  if i%4==0:b.put('strait-pagoda',add(p,(w*1.13,.01,w*.20)),(w*1.22,h*.80,w*1.22),i*.19)
 # Long, separated rails/ballasted bridge and piers taper and really recede past mid-water boats.
 bridge=Mesh();path=[];p1=b.sight(1.12,.648,31);p2=b.sight(.487,.442,112)
 for j in range(33):
  t=j/32;s=1-t;p=add(mix(p1,p2,t),(-1.3*4*t*s,.20*sin(t*pi),0));path.append(p)
  if j%2==0:
   H=max(.28,p[1]+.56);bridge.rod((p[0],p[1]-H,p[2]),add(p,(0,-.08,0)),.15,.18,(162,186,193),8)
 band(bridge,path,[(-.72,-.13),(-.72,.02),(-.60,.08),(.60,.08),(.72,.02),(.72,-.13)],(195,208,213))
 for dx in [-.47,.47]:
  band(bridge,[add(p,(dx,.11,0)) for p in path],[(-.035,-.02),(-.035,.045),(.035,.045),(.035,-.02)],(99,116,128))
 b.mesh('strait-viaduct',bridge);b.put('strait-viaduct')
 for j in range(8):
  u=.55+.16*(j%3)+.04*sin(j);v=.488+.019*(j%4);p=b.sight(u,v,69-j*3.2)
  b.prim('bevel','pearl',p,(.42,.145,1.08),a=j*.8);b.prim('bevel','silver',add(p,(0,.134,0)),(.26,.13,.52),a=j*.8)
 pass
def main():
 root=Path(sys.argv[1]);out=Path(sys.argv[2]);out.mkdir(exist_ok=True,parents=True)
 fs=['01-canal-vault','atrium-engine-upgrade','aquarium-engine-upgrade','04-rooftop-pool','05-coastal-overlook'];recipes=[station,atrium,aquarium,roof,coast]
 for no,(f,fn)in enumerate(zip(fs,recipes),1):
  d=json.loads((root/(f+'.json')).read_text());b=Builder(d);fn(b);d['id']='fidelity-'+str(no)
  ti={o.get('instance')for o in d['objects']}; d['templates']=[t for t in d['templates']if t['id'] in ti]
  used={t['mesh'][7:] for t in d['templates']if t['mesh'].startswith('custom:')}; d['meshes']=[m for m in d['meshes']if m['id']in used]
  fn1=out/('%02d-architecture.json'%no);s=json.dumps(d,separators=(',',':'),allow_nan=False);fn1.write_text(s); print(fn1.name,len(s),len(d['objects']),len(d['meshes']),sum(len(k.get('v12',''))//24 for k in d['meshes']))
if __name__=='__main__':main()
