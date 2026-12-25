"""B17 architecture overlay. Input: B16 typed scene documents. No footage, image plates, or world-space sprites."""
import os,sys,json,math,random,struct
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parent/'tools'))
from geometry_kit import *
def clamp(x,a=0,b=1):return max(a,min(b,x))
def select(b,delnames):
 b.d['objects']=[o for o in b.d['objects'] if o.get('instance') not in delnames]
def install(b,name,m,mat='pearl',fin='matte'):
 if len(m.ix): b.mesh(name,m,mat,fin);b.put(name,id='b17-'+name)
def atrium(b):
 select(b,{'geo-recessed-shop-fixtures','geo-courtyard-concourse','geo-shop-lights'})
 r=random.Random(33826)
 # A continuous concave racetrack concourse, projected through camera only at authoring time.
 # In contrast to the previous two plane strips this has a broad turning radius and continuous tangent.
 def arc(t,l):
  u=-.12+1.26*t;v=clamp((u+.12)/1.26)
  h=clamp(1-((u-.574)/(.75 if u<.574 else .67))**2);h=h**.77
  # The plan necks into a deeper central daylight slot instead of reading as a round sports arena.
  slot=math.exp(-((u-.582)/.144)**2)
  # Independently shaped tier outlines; offsets represent physical floors, not video geometry.
  levels=[-.079+.247*h+.060*slot,.151+.13*h+.034*slot,.311+.062*h+.016*slot,.482-.017*h]
  k=min(2,max(0,int(l)));fr=l-k;V=levels[k]*(1-fr)+levels[k+1]*fr
  d=19+15*h+5.25*slot;return b.sight(u,V,d)
 def at(t,l,z=0):
  p=arc(t,l);tang=unit(sub(arc(t+.0001,l),arc(t-.0001,l)));n=unit(cross((0,1,0),tang))
  if dot(n,sub(b.d['camera']['eye'],p))<0:n=mul(n,-1)
  return add(p,mul(n,z))
 def q(m,*pts,c):m.face(*pts,c=c)
 # A single bullnose cross section along all gallery floors, with full visible undersides, a seamless guard
 # and overhanging outer lip. Neutral-white satin/etched stone; no cold metal rail wrapping every opening.
 slabs=Mesh(); lamps=Mesh(); rib=Mesh();rims=Mesh()
 for lev in [0,1,2,3]:
  path=[at(i/20,lev,.18)for i in range(21)]
  band(slabs,path,[(-1.25,-.19),(-1.25,.06),(-1.18,.15),(-.45,.22),(.35,.23),(.63,.19),(.78,.11),(.84,-.03),(.78,-.15),(.60,-.22),(.29,-.24),(-.61,-.24)],(231,229,233))
  if lev in (1,2,3):
   band(rims,[add(p,(0,.36,0))for p in path],[(-.37,-.16),(-.36,.07),(-.19,.12),(-.15,.13),(.16,.13),(.20,.06),(.19,-.13)],(204,205,213))
   # Real thin brushed top rail with interrupted supports; no luminous blue lines.
   band(rib,[add(p,(0,.64,0))for p in path],[(-.082,-.022),(-.05,.044),(.05,.044),(.08,-.022)],(217,215,217))
   for j in range(11):
    p=at((j+.2)/11,lev,.25);rib.rod(add(p,(0,.30,0)),add(p,(0,.65,0)),.027,.027,(158,155,158),4)
 for i in range(16):
  # Warm pinpoints built as spherical lenses rather than a continuous artificial strip.
  for l in range(3):
   P=at((i+.23)/16,l+.06,.12);lamps.rod(P,add(P,(0,-.075,0)),.058,.089,(253,239,212),5)
 install(b,'sunroom-tiers',slabs);install(b,'sunroom-caps',rims);install(b,'sunroom-rail',rib);install(b,'sunroom-lenses',lamps,'pearl','glow')
 # Seal both the clerestory-to-gallery junction and the wall below the ground floor; the first 
 # round-concourse cut exposed sky between independently authored architectural modules.
 collar=Mesh();skirting=Mesh()
 for j in range(50):
  ends=[]
  for t in [j/50,(j+1)/50]:
   top=at(t,0,-.44);low=at(t,3,-.28);u=-.12+1.26*t
   edgeuv=[(-.12,-.01),(.0,.025),(.1,.05),(.2,.075),(.3,.088),(.4,.109),(.45,.123),(.5,.148),(.55,.182),(.6,.156),(.65,.124),(.7,.100),(.75,.081),(.8,.065),(.85,.048),(.9,.027),(1,-.013),(1.14,-.05)]
   lo,hi=next(((l,h)for l,h in zip(edgeuv,edgeuv[1:])if l[0]<=u<=h[0]),(edgeuv[-2],edgeuv[-1]))
   roofV=lo[1]+(hi[1]-lo[1])*clamp((u-lo[0])/(hi[0]-lo[0]));rr=b.sight(u,roofV-.004,29.0-11*abs(u-.55))
   ends.append([top,mix(top,rr,.40),mix(top,rr,.75),rr,low,(low[0],-.65,low[2])])
  for k,cc in enumerate([(220,220,227),(234,232,237),(244,242,245)]):
   q(collar,ends[0][k],ends[1][k],ends[1][k+1],ends[0][k+1],c=cc)
  q(skirting,ends[0][4],ends[1][4],ends[1][5],ends[0][5],c=(154,170,162))
 install(b,'sunroom-crown',collar);install(b,'sunroom-foot',skirting)
 # Each bay has its own shell and real depth (rolled soffit, recessed door/window reveals, service counters,
 # two or three floors of occupied shops). Partition by level to keep vertex counts bounded.
 for lev in range(3):
  shell=Mesh(); fit=Mesh(); small=Mesh(); lens=Mesh(); foliage=Mesh();nb=[17,17,16][lev]; cuts=[0]
  for j in range(1,nb):cuts.append(j/nb+.0095*sin(j*1.49+.66*lev))
  cuts.append(1)
  for j in range(nb):
   a,e=cuts[j],cuts[j+1];shade=r.choice([(58,52,45),(76,65,52),(108,99,74),(80,91,86),(113,88,65),(65,71,76),(132,108,82)])
   def P(x,h,z):return at(a+(e-a)*x,lev+.915-h*.798,z)
   def panel(m,x0,x1,h0,h1,z,c):
    q(m,P(x0,h0,z),P(x1,h0,z),P(x1,h1,z),P(x0,h1,z),c=c)
   def cube(m,x0,x1,h0,h1,z0,z1,c,sides=True):
    panel(m,x0,x1,h0,h1,z1,c)
    q(m,P(x0,h1,z0),P(x1,h1,z0),P(x1,h1,z1),P(x0,h1,z1),c=mul(c,1.065))
    if sides:
     q(m,P(x0,h0,z0),P(x0,h0,z1),P(x0,h1,z1),P(x0,h1,z0),c=mul(c,.90))
     q(m,P(x1,h0,z0),P(x1,h0,z1),P(x1,h1,z1),P(x1,h1,z0),c=mul(c,.84))
   recess=2.05+r.random()*1.4;panel(shell,0,1,-.13,1.13,-recess,shade)
   q(shell,P(0,.99,-recess),P(1,.99,-recess),P(1,1,.0),P(0,1,.0),c=(184,178,166))
   q(shell,P(0,0,-recess),P(1,0,-recess),P(1,-.06,.16),P(0,-.06,.16),c=(177,164,140))
   # Widely spaced sculpted pier, half-depth and warm bottom reveal; secondary bays stay open.
   if j%2==0:
    A=P(.02,0,-.18);E=P(.02,1.05,-.18);shell.rod(A,E,.20,.23,(199,205,218),12)
   cube(shell,0,.044,.0,1.04,-recess,-.4,(125,125,126))
   kind=(j+2*lev)%5;palette=[[ (199,162,107),(189,108,75),(227,204,167),(107,137,119)],[(172,81,64),(204,136,103),(124,156,137),(239,208,156)],[(192,183,151),(103,123,159),(134,159,151),(205,142,101)]][(j+lev)%3]
   if kind in (0,1,3): # market, cafe or library, not a repeated token door
    for hh in ([.15,.35,.55]if kind==3 else [.13,.40]):
     cube(fit,.11,.92,hh,hh+.025,-recess+.07,-recess+.59,(142,112,84),False)
     for g in range(5):
      x=.12+g*.156;hh1=r.uniform(.045,.145);w=r.uniform(.040,.093)
      panel(small,x,x+w,hh+.026,hh+.026+hh1,-recess+.55,r.choice(palette))
    if kind!=3:
     cube(fit,.32,.87,0,.22,-1.35,-.86,(135,113,87))
     cube(fit,.30,.90,.22,.25,-1.4,-.81,(221,206,177))
   elif kind==2: # open restaurant, timber screens and picture wall
    for k in range(4):
     x=.11+k*.21;cube(fit,x,x+.16,.32,.74,-recess+.02,-recess+.12,(212,193,149));panel(small,x+.022,x+.134,.39,.65,-recess+.14,r.choice(palette))
    for x in [.24,.70]:
     cube(fit,x-.11,x+.13,.23,.26,-1.76,-1.03,(137,96,60));cube(fit,x-.022,x+.022,0,.23,-1.56,-1.34,(93,92,84))
   else: # shop with awning, stacked cabinets and unlit deeper doors
    for k in range(5):
     x=.11+.113*k;q(fit,P(x,.74,-.5),P(x+.113,.74,-.5),P(x+.113,.83,-1.15),P(x,.83,-1.15),c=(165,98,70)if k%2 else(220,188,140))
    cube(fit,.09,.33,0,.54,-2.10,-1.88,(179,142,112));panel(fit,.56,.92,0,.78,-recess+.035,(48,52,54))
   if (j+lev)%3==1:
    cube(fit,.27,.76,.81,.93,-1.65,-1.52,(75,71,66),False)
    for k in range(4):
     x=.31+k*.1;panel(lens,x,x+.036,.84,.84+r.uniform(.03,.075),-1.506,r.choice([(246,217,149),(253,231,197),(194,225,210)]))
   # Indoor trees break up the white guard line and silhouette actual bays.
   if (j+lev)%4==1:
    cp=P(.76,.01,-.52);H=.72+.2*r.random()
    fit.rod(cp,add(cp,(0,.40,0)),.16,.23,(161,147,124),8)
    fit.rod(add(cp,(0,.37,0)),add(cp,(0,H+.18,0)),.031,.019,(97,86,61),6)
    for k in range(5):
     ang=k*2.4; top=add(cp,(.17*cos(ang),H+.16+.07*sin(k*1.3),.17*sin(ang)));rad=.16+.065*r.random()
     def tuftp(u,v0):
      a0=2*pi*u;b0=-1.5+3*v0;return add(top,(rad*cos(a0)*cos(b0),rad*.72*sin(b0),rad*sin(a0)*cos(b0))),mul((69,113,63),.80+.24*v0)
     foliage.surface(tuftp,5,2,True)
  for m,n in [(shell,'cases'),(fit,'interiors'),(small,'wares'),(lens,'signs'),(foliage,'trees')]:install(b,'sunroom-'+n+str(lev),m,'pearl','glow'if n=='signs'else'matte')
def aquarium(b):
 select(b,{'geo-moulded-portal','geo-tank-return'})
 def wp(u,v,z):
  e,ray=b.ray(u,v);return add(e,mul(ray,(z-e[2])/ray[2]))
 shell=Mesh();prev=[]
 # Semi-monocoque glossy end wall surrounding a real traversable porthole. In horizontal section this is
 # a thick C jamb, structurally between the two bodies of water rather than a decorative hoop in open air.
 def rounded(x,y,dx,dy,r,s,t):
  ca=cos(t);sa=sin(t);return x+math.copysign(dx-r,ca)+r*ca,y+math.copysign(dy-s,sa)+s*sa
 UV=[]
 for q in range(4):
  a=q*pi*.5;cx=(1 if q in (0,3)else -1);cy=(1 if q in (0,1)else -1)
  for i in range(13):
   t=a+i*pi/24;co,si=cos(t),sin(t)
   UI=.30+cx*(.173-.065)+.065*co;VI=.471+cy*(.131-.056)+.056*si
   UO=.206+cx*(.385-.066)+.066*co;VO=.335+cy*(.29-.075)+.075*si
   
   UV.append((UI,VI,UO,VO))
 # Tessellate the straight walls of the opening as well as its corners. The outside glides into
 # the trapezoid glazing as a large inverse S rather than making a vertical pillar with cosmetic roundover.
 coarse=UV[:];UV=[]
 for ix,P in enumerate(coarse):
  Q=coarse[(ix+1)%len(coarse)]
  N=max(1,math.ceil(max(abs(P[2]-Q[2]),abs(P[3]-Q[3]))/.025))
  for it in range(N):
   ui,vi,uo,vo=mix(P,Q,it/N);weight=clamp((uo-.425)/.136)
   target=.507+.099*math.exp(-((vo-.445)/.10)**2) +.080*math.exp(-((vo-.215)/.086)**2)-.032*clamp((vo-.515)/.104)
   uo=uo*(1-weight)+target*weight
   UV.append((ui,vi,uo,vo))
 for f,z,cc in [(0,-13.05,(172,181,190)),(.015,-12.70,(181,192,200)),(.036,-12.39,(213,218,226)),(.075,-12.26,(240,238,238)),(.16,-12.21,(246,242,243)),(.41,-12.18,(244,239,240)),(.65,-12.12,(237,234,239)),(.85,-12.12,(232,232,239)),(.96,-12.20,(208,219,227)),(1.0,-12.35,(190,202,211))]:
  row=[]
  for i,(ui,vi,uo,vo) in enumerate(UV):
   u=ui*(1-f)+uo*f;v=vi*(1-f)+vo*f
   # Rib widens as it approaches the display, where it curls backwards toward the glass.
   curve=-.33*max(0,(u-.46)*8)**2*f+ .11*sin(pi*f)
   p=wp(u,v,z+curve);n=(.115*(u-.31)/.25,.18*(.47-v)/.18,1)
   row.append(shell.v(p,n,mul(cc,.99+.014*cos(i*.11))))
  if prev:
   for j in range(len(row)):k=(j+1)%len(row);shell.quad(prev[j],prev[k],row[k],row[j])
  prev=row
 install(b,'seafoam-gallery-shell',shell,'pearl','pearlescent')
 # Harbor pier runs from near right pier with pylons, fenders, lamp poles and a gangway to distant left.
 dock=Mesh();fixtures=Mesh();r=random.Random(811)
 end0=b.floor(.434,.565,.21);end1=b.floor(.276,.516,.21);delta=unit(sub(end1,end0));side=unit(cross((0,1,0),delta));span=math.dist(end0,end1)
 def pt(t,x,h):return add(add(mix(end0,end1,t),mul(side,x)),(0,h,0))
 for j in range(38):
  l=j/38;h=(j+.94)/38;p,q1,s,t=pt(l,-.52,0),pt(l,.52,0),pt(h,.52,0),pt(h,-.52,0)
  dock.face(p,q1,s,t,c=r.choice([(200,191,172),(191,179,160),(204,192,168)]),n=(0,1,0))
  for dx in [-1,1]:
   A=pt(l,dx*.54,-.13);B=pt(h,dx*.54,-.13);dock.face(A,B,add(B,(0,.14,0)),add(A,(0,.14,0)),c=(169,180,178))
   if j%5==0:
    p=pt(l,dx*.55,-.82);dock.rod(p,add(p,(0,1.26,0)),.082,.094,(93,100,91),7);dock.rod(add(p,(0,1.25,0)),add(p,(0,1.31,0)),.115,.107,(220,219,211),8)
    t=pt(l+.01,dx*.58,-.1);fixtures.rod(t,add(t,(0,-.41,0)),.072,.053,(60,68,77),8)
   if dx==1 and j in (7,18,29):
    p=pt(l,.47,0);fixtures.rod(p,add(p,(0,1.4,0)),.029,.024,(159,168,166),8);fixtures.rod(add(p,(0,1.39,0)),add(p,(0,1.55,0)),.065,.079,(244,235,199),8)
 install(b,'marina-quayside',dock);install(b,'marina-hardware',fixtures)
 for n,o in enumerate([o for o in b.d['objects'] if o.get('instance')=='geo-showcase-yacht']):
  x=pt([.49,.30,.17][n],[-1.43,-1.59,-1.57][n],0)
  o['position']=[x[0], [.59,.74,.83][n],x[2]];o['size']=[a*k for a,k in zip(o['size'],[1.19,1.26,1.47])];o['rotation']=yaw(-.13+.11*n)
 # Give the small marina's white hull a white gunwale and flying bridge: actual cabin overhangs,
 # tinted slanted windshields, antennae and mooring cleats. No screen-facing texture.
 M=Mesh()
 for n,o in enumerate([o for o in b.d['objects'] if o.get('instance')=='geo-showcase-yacht']):
  x,y,z=o['position'];w=o['size'][0]*.23;length=o['size'][2]*.5
  for dz,W,alt in [(-.03,1,.43),(.23,.76,.71)]:
   C=(x,y+alt,z+length*dz);M.box(C,(w*W, .255,length*.53*W),(219,232,232))
   M.box(add(C,(0,.145,0)),(w*W*1.10,.065,length*.63*W),(245,243,231))
   if dz>0:
    M.box(add(C,(0,.03,-length*.26*W)),(w*W*.78,.135,.03),(69,118,143));M.rod(add(C,(.1,.14,.04)),add(C,(.13,.62,-.02)),.016,.007,(236,237,233),6)
 install(b,'marina-flybridges',M)
 # Remove only the planter and its five branches intruding into lower dolphin's swim lane.
 b.d['objects']=[o for o in b.d['objects'] if o['id']not in {'geo-obj-'+str(k)for k in range(46,52)}]
 # Long side and end constitute ONE swept blue tank, not two seamed mirror boxes. Keeps actual optical 
 # glass at x=3.56, floor, control-volume and actor rig untouched.
 select(b,{'geo-tank-back-sweep'})
 b.d['objects']=[o for o in b.d['objects'] if o['id']!='right-tank-blue-water-back']
 tank=Mesh();xz=[(3.24+i*.12,-15.1)for i in range(12)]
 xz+= [(4.56+2.24*sin(.5*pi*j/23),-12.86-2.24*cos(.5*pi*j/23))for j in range(24)]
 xz+= [(6.8,-12.86+18.14*j/42)for j in range(1,43)]
 rows=[]
 for k in range(11):
  v=k/10;y=.105+v*5.48;row=[]
  for j,(x,z)in enumerate(xz):
   dx=xz[min(j+1,len(xz)-1)][0]-xz[max(0,j-1)][0];dz=xz[min(j+1,len(xz)-1)][1]-xz[max(0,j-1)][1]
   col=mix((21,143,165),(74,216,223),v**.7);col=mul(col, .91+.1*sin(.7*v+.13*z)+.025*sin(z+y*.4))
   row.append(tank.v((x,y,z),(-dz,0,dx),col))
  rows.append(row)
 for k in range(len(rows)-1):
  for j in range(len(xz)-1):tank.quad(rows[k][j],rows[k][j+1],rows[k+1][j+1],rows[k+1][j])
 install(b,'continuous-azure-tank',tank,'aqua','matte')
def projected(b,p):
 c=b.d['camera'];e=c['eye'];f=unit(sub(c['target'],e));s=unit(cross(f,(0,1,0)));up=cross(s,f);t=math.tan(math.radians(c['fov'])*.5);v=sub(p,e);dep=dot(v,f);return (.5+dot(s,v)/(2*t*dep), .5-dot(up,v)/(2*t*dep),dep)
def coast(b):
 R=random.Random(61829)
 # Replace the four repeated 5,000-vertex striped cylinder kits with four different white coastal
 # buildings. Keep existing asset IDs, object anchors, legacy instance references and scale convention.
 for style in range(4):
  m=Mesh();name='seafront-block'+str(style);rx=[.86,.86,.9,.78][style];rz=[.72,.72,.76,.67][style]
  def superxy(a):
   powr=[.58,.78,.46,.96][style]
   return (math.copysign(abs(cos(a))**powr,cos(a)), math.copysign(abs(sin(a))**powr,sin(a)))
  def level(u,v):
   a=2*pi*u;h=-1+2*v
   # Stepped penthouses, tapered shoulders, rounded barrel-vaulted parapets.
   cap=clamp((v-[.65,.79,.69,.78][style])/[.35,.21,.31,.22][style]); rad=(1-.04*v)*(1-[.49,.37,.23,.65][style]*cap**1.1)
   gx,gz=superxy(a);return(rx*gx*rad,h,rz*gz*rad),mul((249,246,237),.98+.018*cos(a*2+.5))
  m.surface(level,28,11,True)
  m.face(*(level(i/28,1)[0] for i in range(28)),c=(245,243,231),n=(0,1,0))
  # Interrupt the horizontal fenestration with broad white pilasters. Individual windows sit into
  # separated white rendered walls, rather than concentric stacked rings and dense black stripes.
  nr=[5,4,3,6][style]
  for j in range(nr):
   a0=.09+j*.78/nr;a1=a0+.35/nr
   for side in range(4):
    nw=[2,2,1,2][style]
    for col in range(nw):
     w0=(side+.18+col*.31)/4;w1=w0+(.038 if style!=2 else .052)
     xx=[(w0,a0),(w1,a0),(w1,a1),(w0,a1)]
     pts=[]
     for u,v in xx:
      (x,y,z),_=level(u,v);pts.append((x*1.008,y,z*1.008))
     m.face(*pts,c=[(167,192,202),(178,201,208),(168,192,202),(183,204,207)][(col+j+side)%4])
  for j in [0,1]:
   hh=[.08,.66][j];ring=[]
   for i in range(29):
    p,c=level(i/28,hh);ring.append((p[0]*1.017,p[1],p[2]*1.017))
   band(m,ring,[(-.004,-.019),(-.006,.017),(.013,.025),(.026,.014),(.021,-.014)],(238,239,231))
  if style in (0,3):
   m.rod((.04,.99,.01),(.045,1.09,.01),.065,.039,(240,242,234),9)
  # Pack directly as a signed normalized, local mesh. Existing instance dimensions are half-extents.
  asset=pack_norm_mesh(name,[(x,y/.99 if -.98<y<.98 else clamp(y,-1,1),z)for x,y,z in m.p],m.n,m.c,m.ix)
  b.d['meshes'][next(j for j,m0 in enumerate(b.d['meshes'])if m0['id']==name)]=asset
 # Frontmost distinct architecture by placement and proportion; lower rear tiers so the near white
 # landmarks rise from organic city blocks instead of marching along a uniformly tall line.
 towerObjects=[o for o in b.d['objects']if o.get('instance','').startswith('geo-seafront-block')]
 for o in towerObjects:
  x,y,z=o['position'];u,v,depth=projected(b,(x,y,z));sx,sy,sz=o['size']
  fac= (.88+.18*R.random()) if u<.43 else (.74+.36*R.random())
  if u<.20:fac*=1.18
  if .20<u<.29:fac*=1.12
  o['position'][1]=y+.495*sy*(fac-1)
  o['size']=[sx*R.uniform(.93,1.24),sy*fac,sz*R.uniform(.94,1.21)]
 # Dedicated foreground architectural anchors, white hotel wing, red pagoda and cream low cones, with
 # 3D roof profiles and off-axis footprint. Set feet on the town terrain's real walkable elevation.
 def place(cam_u,cam_v,temp,w,h,d,spin=0):
  x,y,z=b.floor(cam_u,cam_v,.31);i=len(b.d['objects']);o=dict(id='b17-shore-'+str(i),instance=temp,position=[x,y+h*.49,z],size=[w,h,d],rotation=yaw(spin));b.d['objects'].append(o)
 # Source left tower group ascends under tree along the boardwalk; right near shore is markedly larger.
 for u,v,w,h,st in [(.111,.544,2.06,7.2,1),(.163,.574,2.68,6.7,0),(.204,.566,1.98,5.8,3),(.094,.567,2.85,4.4,2),(.226,.557,2.15,4.25,1),(.277,.561,2.35,2.37,0),(.686,.647,2.72,2.95,2),(.719,.651,2.84,3.42,1),(.782,.648,2.08,3.2,2),(.808,.657,2.80,3.3,0),(.892,.624,2.89,3.95,1),(.961,.646,3.26,4.48,0)]:
  place(u,v,'geo-seafront-block'+str(st),w,h,w*.86,R.uniform(-.68,.68))
 # Sculpt low coastlines: keep fixed world XY town pads, undulate only the exposed seaward rim using
 # world-coordinate wavelengths measured in metres; do not perturb sea level, collision or camera.
 for om in [o for o in b.d['objects']if o.get('instance','').startswith('geo-strait-landmass-')]:
  name=om['instance'][4:];mm=next(m for m in b.d['meshes']if m['id']==name);data=bytearray.fromhex(mm['v12']);cc=om['position'];scale=om['size'][0]*.5
  for off in range(0,len(data),12):
   px,py,pz,nx,ny,nz,r,g,bl=struct.unpack_from('<3h3b3B',data,off);x,y,z=[v0+scale*v1/32767 for v0,v1 in zip(cc,(px,py,pz))]
   if abs(x)>155 or z< -170:continue
   # Packed terrain top and near-horizontal rim become irregular berms, sand and layered greenery.
   jitter=(.42*sin(.34*x+.27*z)+.5*sin(.19*x-.39*z)+.24*cos(.85*x+.24*z));dx=.75*jitter;dz=1.06*(.51*sin(x*.22-z*.14)+.32*sin(z*.59+x*.04))
   x+=dx;z+=dz;w=.54+.18*sin(x*.49+z*.29)+.14*cos(.30*x-z*.26)+.15*sin(x*.14+z*.70)
   if g>r*1.01:
    c=mix((73,113,72),(129,168,101),clamp(w))
   else:c=mix((175,169,142),(225,222,192),clamp(w))
   y+=.095+.15*w
   pp=[max(-32767,min(32767,round((x0-x1)*32767/scale)))for x0,x1 in zip((x,y,z),cc)]
   struct.pack_into('<3h',data,off,*pp);struct.pack_into('<3B',data,off+9,*rgb(c))
  mm['v12']=data.hex()
 # Broken mixed street-tree rows partly screen terrace feet; same mesh already present, no added mesh memory.
 for j in range(93):
  if j<50:u=R.uniform(.044,.39);v=R.uniform(.535,.58)
  else:u=R.uniform(.646,1.018);v=R.uniform(.596,.648)
  if .32<u<.41 and v>.552:continue
  p=b.floor(u,v,.48);h=R.uniform(.62,1.65);W=h*R.uniform(.69,1.06)
  o=dict(id='b17-grove-'+str(j),instance='geo-coast-leaves',position=[p[0],p[1]+.38*h,p[2]],size=[W,h,W*.82],rotation=yaw(R.random()*6.28));b.d['objects'].append(o)
 # Re-quantizing a 1.3-km coastal asset can turn individual sub-pixel shoreline triangles into zero-area 
 # geometry. Filter only those after quantization; leave the document's strict decoder validation enabled.
 for m in [m for m in b.d['meshes']if m['id'].startswith('strait-landmass-')]:
  p=[tuple(x/32767 for x in q[:3])for q in struct.iter_unpack('<3h3b3B',bytes.fromhex(m['v12']))];ix=bytes.fromhex(m['i16']);tail=bytearray()
  for off in range(0,len(ix),6):
   a,bb,c=struct.unpack_from('<3H',ix,off);n=cross(sub(p[bb],p[a]),sub(p[c],p[a]))
   if dot(n,n)>1.2e-12:tail.extend(ix[off:off+6])
  m['i16']=tail.hex()
 # Query the *actual* 3D coast mesh when planting street trees, and avoid laying new floating islands
 # on the water. Hairline boundaries at hard normal/colour seams share exactly the same displaced point.
 import numpy as np
 tris=[]
 for o in [o for o in b.d['objects']if o.get('instance','').startswith('geo-strait-landmass-')]:
  m=next(m for m in b.d['meshes']if 'geo-'+m['id']==o['instance']);v=np.array([q[:3] for q in struct.iter_unpack('<3h3b3B',bytes.fromhex(m['v12']))])*np.array(o['size'])/(2*32767)+np.array(o['position'])
  ix=np.frombuffer(bytes.fromhex(m['i16']),dtype='<u2').reshape(-1,3);tris.extend(v[ix])
 T=np.array(tris);a=T[:,0];E1=T[:,1]-a;E2=T[:,2]-a
 def ground(u,v):
  eye,rr=b.ray(u,v);O=np.array(eye);dir=np.asarray(rr);p=np.cross(dir,E2);det=(p*E1).sum(1);inv=np.where(np.abs(det)>.000001,1/(det+1e-19),0);t=O-a;uu=(t*p).sum(1)*inv;q=np.cross(t,E1);vv=(q*dir).sum(1)*inv;dist=(q*E2).sum(1)*inv
  hits=dist[(uu>=0)&(vv>=0)&(uu+vv<=1)&(dist>5)&(dist<140)&(abs(det)>.000001)]
  if len(hits)==0:return
  return tuple(O+hits.min()*dir)
 # Restore spatial scale with a sequence of white waterside lodges on a crest, an earth walkway,
 # varying tile roofs, window returns and planted bases rather than 90 identical light cylinders.
 low=Mesh();win=Mesh();plants=Mesh();street=Mesh();count=0
 for j in range(59):
  side=j%3==0;u=R.uniform(.045,.383)if not side else R.uniform(.675,1.02)
  v=(.621-.078*clamp((u-.05)/.333)+R.uniform(-.018,.012))if not side else .651-.02*(u-.70)+R.uniform(-.025,.005)
  p=ground(u,v)
  if not p:continue
  x,y,z=p;h=R.uniform(.48,1.27);wid=R.uniform(.65,1.35);dep=R.uniform(.50,.92)
  if j%3!=2:
   low.box((x,y+.42*h,z),(2*wid,.84*h,2*dep),R.choice([(237,235,218),(241,229,205),(221,224,216),(233,226,214)]))
   ang=R.random();rc=R.choice([(165,85,63),(174,113,86),(211,184,153),(183,145,128),(222,219,205)])
   pts=[(x-wid*1.13,y+.84*h,z-dep*1.1),(x+wid*1.13,y+.84*h,z-dep*1.1),(x+wid*1.13,y+.84*h,z+dep*1.1),(x-wid*1.13,y+.84*h,z+dep*1.1)]
   le=(x-.54*wid,y+.84*h+.50*dep,z);ri=(x+.54*wid,y+.84*h+.50*dep,z)
   low.face(pts[0],pts[1],ri,le,c=rc);low.face(pts[1],pts[2],ri,c=mul(rc,.94));low.face(pts[2],pts[3],le,ri,c=mul(rc,1.04));low.face(pts[3],pts[0],le,c=rc)
   for xo in [-.54*wid,.12*wid,.69*wid]:
    win.face((x+xo-.12*wid,y+.22*h,z+dep+.012),(x+xo+.13*wid,y+.22*h,z+dep+.012),(x+xo+.13*wid,y+.60*h,z+dep+.012),(x+xo-.12*wid,y+.60*h,z+dep+.012),c=(116,147,150),n=(0,0,1))
  for k in range(2):
   if count>=59:break
   px=x+wid*R.uniform(-1.6,1.6);pz=z+dep*R.uniform(-1.8,1.8);ph=R.uniform(.52,1.34);ww=ph*R.uniform(.76,1.15)
   plants.rod((px,y-.03,pz),(px,y+ph*.56,pz),.037,.029,(94,88,61),5)
   old=next(o for o in b.d['objects']if o.get('instance')=='geo-coast-leaves');zz=dict(old);zz.update(id='b17-planted-shoulder-'+str(count),position=[px,y+ph*.76,pz],size=[ww,ph*.76,ww*.9],rotation=yaw(R.random()*6));b.d['objects'].append(zz);count+=1
 for side in range(2):
  row=[]
  for j in range(31):
   u=(.048+j*.0109) if not side else (.66+j*.012);v=(.624-.087*(u-.048)/.327+.005*sin(j*.43))if not side else (.655-.021*(u-.66)/.36+.008*cos(j*.4))
   p=ground(u,v)
   if p and (not row or math.dist(p,row[-1])<4.5):row.append(add(p,(0,.048,0)))
   elif len(row)>1:
    band(street,row,[(-.36,-.036),(-.36,0),(.32,.017),(.37,-.028)],(214,206,178));row=[]
  if len(row)>1:band(street,row,[(-.31,-.034),(-.31,0),(.34,.015),(.38,-.032)],(218,208,182))
 for name,m in [('harbor-village',low),('harbor-windows',win),('shore-groves',plants),('terraced-paths',street)]:install(b,name,m)
# Analytic lateral alignment of the station railway/water/structure. Also used by walk_rebind.py.
CURVE=-.00216
def bend(z):return CURVE*min(0,max(z,-46))**2
def bendder(z):return 2*CURVE*z if -46<z<0 else 0.
def station(b):
 d=b.d;r=random.Random(831);atm=d['environment']['atmosphere'];atm['canal_curve']+=CURVE
 tm={t['id']:t.get('mesh')for t in d['templates']};mm={q['id']:q for q in d['meshes']}
 oldForks=[o for o in d['objects']if o['id']in ['geo-obj-10302','geo-obj-10303']]
 for o in oldForks:o['position'][2]-=2.55;o['position'][0]-=.049
 right=dict(oldForks[0]);right['id']='b17-station-right-pier';right['position']=[2.77,1.827515,-8.83];right['size']=[3.76,3.655029,4.386035];d['objects'].append(right)
 # The reference has one fine bamboo next to the vending case, not a thicket of broad overlapping lime cards.
 for o in d['objects']:
  name=o['id'];x,y,z=o['position']
  if name.startswith('bamboo-') or o.get('instance')=='geo-green-bamboo-leaves':
   o['position']=[-.95+(x+.70)*.69,y*1.05,-3.15+(z+3.10)*.72]
   o['size']=[o['size'][0]*.69,o['size'][1]*1.05,o['size'][2]*.72]
  if o.get('instance')=='geo-wild-border':o['size'][1]*=.52;o['size'][0]*=.90
  if name.startswith('seat-'):
   seq=int(name[5:]);u,v=[(.361,.595),(.406,.544),(.435,.505),(.460,.492),(.477,.483)][min(seq,4)]
   p=b.floor(u,v,.22);o['position']=[p[0],.215,p[2]];o['size']=[.48+.02*(seq%2),.41,.66]
 # Mesh strings built from station-wide scene geometry get the bend at each vertex. Short instances 
 # get the tangent transform. Ship the inverse-normal correction, don't alter packed sky or UV bytes.
 long={'railside-flowerbed','station-clear-canopy','station-glazing-bars','station-trainside-solar-glass','dayline-express-hull','dayline-express-glass','dayline-express-belt','dayline-express-gasket','hero-cabin-formed-roof','film-curved-basin'}
 for o in d['objects']:
  name=o['id'];asset=(tm.get(o.get('instance')) or o.get('mesh') or '').removeprefix('custom:');x,y,z=o['position']
  if name.startswith('hill-')or any(q in asset for q in ['distant-forested-shoulder']):continue
  if asset in long:
   mesh=mm[asset];size=o['size'];c=o['position'];rot=o['rotation'];theta=2*math.atan2(rot[1],rot[3]);cs,ss=cos(theta),sin(theta)
   def tr(p,n):
    X,Y,Z=[p[i]*size[i]*.5 for i in range(3)];ww=(x+X*cs+Z*ss,y+Y,z-X*ss+Z*cs);world=(ww[0]+bend(ww[2]),ww[1],ww[2]);nx,ny,nz=unit(tuple(n[i]*2/size[i] for i in range(3)));nw=(nx*cs+nz*ss,ny,-nx*ss+nz*cs);return world,unit((nw[0],nw[1],nw[2]-bendder(ww[2])*nw[0]))
   if 'v12' in mesh:vv=list(struct.iter_unpack('<3h3b3B',bytes.fromhex(mesh['v12'])));pos=[q[:3]for q in vv];nn=[q[3:6]for q in vv];pp=[tr(mul(p,1/32767),mul(n,1/127))for p,n in zip(pos,nn)]
   else:pp=[tr(p,n)for p,n in zip(mesh['positions'],mesh['normals'])]
   lo=[min(p[i]for p,n in pp)for i in range(3)];hi=[max(p[i]for p,n in pp)for i in range(3)];oc=mix(lo,hi,.5);half=[max(.00001,(hi[i]-lo[i])*.5)for i in range(3)]
   # Reuse original scaling where feasible: very flat mesh sections can otherwise lose triangles after packing.
   if 'v12' in mesh:half=[max(half)]*3
   ro=[(tuple((p[i]-oc[i])/half[i]for i in range(3)),unit(tuple(n[i]*half[i]for i in range(3))))for p,n in pp]
   o['position']=rounded(oc);o['size']=rounded(mul(half,2));o['rotation']=yaw(0)
   if 'v12'in mesh:
    ix=[a[0]for a in struct.iter_unpack('<H',bytes.fromhex(mesh['i16']))];new=pack_norm_mesh(asset,[p for p,n in ro],[n for p,n in ro],[a[6:9]for a in vv],ix);mesh.update(new)
   else:mesh['positions']=[rounded(p)for p,n in ro];mesh['normals']=[rounded(n)for p,n in ro]
  else:
   o['position'][0]+=bend(z)
   # Correct railbeds, horizontal long stones, seat strips & sleepers into the larger-radius reference bend.
   if name.startswith(('rail-','canal-lip-','grass-west','lawn','road','railside-wet-','bank-')) and abs(o['rotation'][0])+abs(o['rotation'][2])<.001:
    t=2*math.atan2(o['rotation'][1],o['rotation'][3]);o['rotation']=yaw(t+math.atan(bendder(z)))
 # Remove excess repeated leaf ellipsoids around the actual modeled finer jointed sprays.
 d['objects']=[o for o in d['objects']if not(o['id'].startswith('bamboo-leaf-')and int(o['id'].split('-')[-1])%2==0)]
 # Recast the prior partial C-profile forks into one smooth bifurcated concrete structural support.
 # Branches terminate in the eave spine at its true elevation, not as bright free-floating spear points.
 go=[o for o in d['objects']if o.get('instance')=='geo-station-cast-fork'];select(b,{'geo-station-cast-fork'})
 M=Mesh()
 def taper(A,E,radfunc,bowfunc):
  def fun(u,v):
   a=2*pi*u
   def cen(t):return add(mix(A,E,t),bowfunc(t))
   p=cen(v);tang=unit(sub(cen(min(1,v+.002)),cen(max(0,v-.002))));r=(1,0,0);sd=unit(cross(tang,r));rr=unit(cross(sd,tang));rx,rz=radfunc(v);P=add(p,add(mul(rr,rx*cos(a)),mul(sd,rz*sin(a))));return P,(237,237,231)
  M.surface(fun,12,8,True)
 taper((0,.035,0),(0,2.44,0),lambda v:(.146+.011*v,.175+.070*v**4),lambda t:(0,0,0))
 for side in [-1,1]:
  taper((0,2.07,0),(.025,3.18,side*1.18),lambda v:(.149-.038*v,.164-.031*v),lambda t:(.018*sin(pi*t),.29*sin(pi*t),-side*.27*sin(pi*t)))
 b.mesh('vault-branch-standard',M,'pearl','pearlescent')
 for f in go:
  if f['id']=='b17-station-right-pier':continue # this nearer footing would intrude into the koi canal.
  x,yy,z=f['position']
  if f['id']=='geo-obj-10305':
   z=-11.48;x=2.70+atm['canal_curve']*z*z
  b.put('vault-branch-standard',(x,.005,z),id=f['id'])
 trim=Mesh()
 for side in [-1,1]:
  path=[]
  for k in range(19):
   z=.65-44.1*k/18;x=(-1.16 if side==-1 else 2.65)+atm['canal_curve']*z*z;path.append((x,3.205,z))
  sec=[(-.13,-.045),(-.112,.095),(-.065,.139),(.046,.139),(.108,.09),(.129,-.042),(.059,-.084),(-.065,-.084)]
  band(trim,path,sec,(230,235,226))
 install(b,'vault-eave-spines',trim,'pearl','pearlescent')
 # Thin and ground the west-side mass behind the seats rather than leave a shelf of hovering cloned shrubs.
 for o in d['objects']:
  if o['id'].startswith('west-shrub'):
   o['position'][0]-=.41;o['position'][1]*=.48;o['size']=[o['size'][0]*.66,o['size'][1]*.40,o['size'][2]*.74]
  if o['id'].startswith('seat-'):
   seq=int(o['id'][5:]);o['size']=[.81-.045*seq,.50-.017*seq,.65];o['position'][1]=o['size'][1]*.48

 for o in d['objects']:
  if o['id']=='b17-station-right-pier':
   # Shift the foot toward the walkway while keeping the top tucked against the outer canopy ring.
   o['position'][0]-=.53;o['rotation']=[0,0,-.116,.99324918]
