from geometry_kit import *
def vending_and_banks(b):
 # Three separately illuminated shelves under a physically modeled dark cabinet lip; reuse purchased-pop-can meshes.
 rem=[];rr=random.Random(4)
 for o in b.d['objects']:
  k=o['id']
  if k.startswith(('fridge-','drink-','shelf-')) or o['instance']=='geo-vendor-detail':o['position'][0]-=.15
  if k.startswith(('drink-','shelf-')):
   row=int(k.split('-')[-1] if k.startswith('shelf-')else k.split('-')[-2]);dy=(row*.086-.015)
   if row==3:rem.append(k)
   else:o['position'][1]+=dy;o['position'][2]-=.007
  if k.startswith('rail-road'):o['size'][0]=1.20;o['position'][0]+=.22
  if k.startswith('canal-lip-east'):o['size'][0]*=.62
 b.d['objects']=[o for o in b.d['objects']if o['id']not in rem]
 verge=Mesh()
 for j in range(95):
  z=-44.85+44.35*j/94;xx=2.58-.00135*z*z;curve=.026*sin(z*.75)+.008*sin(z*2.33);p=(xx+curve,.06,z)
  if j:
   qs=[(p[0]+x,y,p[2]) for x,y in [(-.070,-.10),(-.006,.033),(.065,.100),(.17,.133),(.39,.108),(.58,.033)]]
   for l in range(5):verge.face(pt[l],qs[l],qs[l+1],pt[l+1],c=[(108,143,85),(140,174,71),(155,190,78),(148,181,75),(123,160,74)][l],n=(-.12,1,0))
  pt=[(p[0]+x,y,p[2]) for x,y in [(-.070,-.10),(-.006,.033),(.065,.100),(.17,.133),(.39,.108),(.58,.033)]]
  if j%3==0:b.put('wild-border',add(p,(.23,.070,0)),(.23,.66,.85),0)
 b.mesh('railside-flowerbed',verge,'pearl','grass');b.put('railside-flowerbed')
def interior(b,pc,W,orient):
 # Reference: shoji and tatami, one low ebony table; not a sofa or modern convention lounge.
 M=Mesh();dark=(67,77,67);paper=(231,224,197);sage=(186,191,141)
 # Projecting front/side returns let the shadowed interior read as a room inside a transparent capsule.
 M.box((0,1.12,-W*.182),(W*.535,1.51,.075),paper)
 for k in range(6):
  xx=(-.254+.100*k)*W;M.box((xx,1.12,-W*.178),(.028,1.49,.043),(104,113,94))
 for y in [.60,.88,1.16,1.44,1.73]:M.box((0,y,-W*.174),(W*.532,.018,.032),(137,137,111))
 M.box((0,1.735,-W*.168),(W*.55,.103,.105),dark);M.box((0,.462,-W*.170),(W*.55,.100,.10),dark)
 for sign in [-1,1]:
  x=sign*W*.266
  M.box((x,1.12,.01),(.081,1.49,W*.43),(212,208,178)if sign>0 else(154,177,167))
  for j in range(6):M.box((x-sign*.053,1.13,(j*.073-.167)*W),(.044,1.46,.022),(97,111,93))
  for y in [.6,.89,1.17,1.45,1.72]:M.box((x-sign*.054,y,.016),(.032,.018,W*.43),(129,135,109))
  M.box((x-sign*.03,1.14,W*.221),(.15,1.59,.11),(66,83,77))
 # Projected room floor is four tatami mats, bordered separately, running to the glazed front threshold.
 for i in (-1,1):
  for j in (-1,1):
   M.box((i*W*.127,.455,.07+j*W*.097),(W*.252,.060,W*.192),mul(sage,1.01+.05*i-.024*j))
   for xx in (-1,1):M.box((i*W*.127+xx*W*.116,.488,.07+j*W*.097),(.021,.011,W*.191),(111,127,91))
 M.box((0,.725,.09),(W*.199,.078,.53),(54,58,54))
 for i in [-1,1]:
  for j in [-1,1]:M.box((i*W*.084,.601,.09+j*.19),(.069,.218,.064),(61,65,59))
 # Two low Japanese indigo zabuton on opposite sides of the table.
 for sign in [-1,1]:M.box((sign*W*.120,.508,.085),(.24,.035,.34),(75,76,108))
 b.mesh('furnished-teahouse',M);b.put('furnished-teahouse',pc,a=orient)
 # Three-dimensional sloping canopy perimeter echoes the two inward sweep directions seen from the bridge.
 P=Mesh()
 for lev in [0,1]:
  path=[]
  for j in range(51):
   u=-.12+j*1.22/50;v=(.174+.142*math.sin(pi*max(0,min(1,u))) if lev==0 else .041+.168*math.sin(pi*max(0,min(1,u))))
   dep=12.5+9.1*math.sin(pi*max(.01,min(.99,u)));p=b.sight(u,v,dep);path.append(p)
  band(P,path,[(-.51,-.09),(-.48,.05),(-.39,.14),(.33,.16),(.45,.10),(.47,-.05),(.37,-.14),(-.39,-.16)],(212,221,234))
  for j in range(1,49,3):
   p=path[j];col=(185,201,218);P.rod(add(p,(0,.07,0)),add(p,(0,.52,0)),.029,.027,col,5)
 b.mesh('clerestory-bands',P);b.put('clerestory-bands')
def foreground_daisies(b,py):
 # Hand-authored compound flower heads with individual lancet petals, ocher centers and leaves.
 m=Mesh();R=random.Random(68)
 for j in range(11):
  x,z=R.uniform(-.58,.58),R.uniform(-.52,.52);h=R.uniform(.20,.51);base=(x,0,z);head=(x+R.uniform(-.10,.10),h,z+R.uniform(-.08,.08))
  m.rod(base,head,.013,.008,(83,119,47),4);ang=R.uniform(0,6.28);pitch=R.uniform(.45,1.1)
  a=(cos(ang),0,sin(ang));c=(-sin(ang)*cos(pitch),sin(pitch),cos(ang)*cos(pitch));n=unit(cross(c,a));rad=R.uniform(.075,.135);yellow=(237,183,70)
  for k in range(10):
   ang2=2*pi*k/10;L=rad*R.uniform(.88,1.1);d=add(mul(a,cos(ang2)),mul(c,sin(ang2)));sd=mul(add(mul(a,-sin(ang2)),mul(c,cos(ang2))),rad*.21);mid=add(head,mul(d,.56*L));end=add(head,mul(d,L))
   m.face(add(head,mul(d,rad*.15)),add(mid,sd),add(end,mul(sd,.39)),sub(end,mul(sd,.39)),sub(mid,sd),c=(255,252,232) if j%4 else (255,218,121),n=n)
  ring=[]
  for i in range(10):ring.append(m.v(add(add(head,mul(n,.009)),mul(add(mul(a,cos(i*pi/5)),mul(c,sin(i*pi/5))),rad*.25)),n,yellow))
  cix=m.v(add(head,mul(n,.018)),n,(218,145,54))
  for k in range(10):m.ix.extend((cix,ring[k],ring[(k+1)%10]))
 b.mesh('wild-daisies',m)
 for i,(u,v,sc) in enumerate([(.832,.917,1.28),(.935,.861,1.02),(.88,.97,1.24),(.981,.945,1.29),(.777,.895,.97),(.81,.819,1.1),(.77,.755,.84),(.694,.97,1.13),(.055,.77,.83),(.13,.888,.98),(.30,.97,.56)]):
  sc*=1.48 if u>.80 and v>.86 else 1; b.put('wild-daisies',py(u,v),(sc,sc,sc),i*1.15)
def atrium_shell(b):
 # Upper peripheral window gallery, with formed lintels, glazing reveal and recessed retail lighting.
 # The profile bends around both sides: real floors and soffits, not bands suspended in an empty dome.
 room=Mesh();R=random.Random(335)
 def roofline(u):return .033+.213*max(0,1-abs(u-.556)*1.85)**.72
 def mall(u,level,deep=0):
  dist=10.8+13*max(0,1-abs(u-.55)*1.75)
  return b.sight(u,roofline(u)+.150*level, dist+deep)
 def quad(m,a,b1,c,d,col):m.face(a,b1,c,d,c=col,n=unit(sub((3.74,3.08,5),mix(a,c,.5))))
 for j in range(19):
  u=-.11+j*.064;end=u+.064;top=mall(u,0); top2=mall(end,0)
  lo=mall(u,1);lo2=mall(end,1);ct=mix(lo,top,.65);ct2=mix(lo2,top2,.65)
  # Deep shaped bright canopy with darker soffit, integrated into the previously open structure.
  quad(room,top,top2,mix(top2,lo2,.20),mix(top,lo,.20),(207,219,232))
  quad(room,mix(top,lo,.20),mix(top2,lo2,.20),mix(mall(end,0,1.4),mall(end,1,1.4),.25),mix(mall(u,0,1.4),mall(u,1,1.4),.25),(164,182,204))
  quad(room,mix(lo,top,.12),mix(lo2,top2,.12),mix(lo2,top2,-.09),mix(lo,top,-.09),(208,219,231))
  a=mix(top,lo,.18);aa=mix(top2,lo2,.18)
  c=mix(lo,top,.13);cc=mix(lo2,top2,.13)
  quad(room,a,mix(a,aa,.17),mix(c,cc,.17),c,(171,189,206))
  # Genuine recessed floor extending into the shop; secondary store colors are warm cream, timber and terracotta.
  f,g=mall(u,1,1.30),mall(end,1,1.30);quad(room,c,cc,g,f,(161,174,184))
  p0=mix(mall(u,0,1.54),mall(u,1,1.54),.22);p1=mix(mall(end,0,1.54),mall(end,1,1.54),.22)
  col=R.choice([(118,134,144),(166,135,111),(130,153,158),(156,130,120),(139,143,131)])
  quad(room,p0,p1,g,f,col)
  # Horizontal storefront header, individual display cases, large glazing doors and two warm fixtures.
  for h in [.32,.61]:
   x=mix(p0,f,h);y=mix(p1,g,h);quad(room,x,y,add(y,(0,-.045,0)),add(x,(0,-.045,0)),(204,187,157))
  for k in range(3):
   x=mix(mix(p0,p1,.17+k*.27),mix(f,g,.17+k*.27),.56);q=mix(p1,aa,.04);side=mul(unit(sub(p1,p0)),.085);up=(0,.14,0);room.face(sub(x,side),add(x,side),add(add(x,side),up),add(sub(x,side),up),c=R.choice([(222,189,131),(182,122,93),(185,189,169)]),n=unit(sub((3.74,3.08,5),x)))
  for k in [.28,.78]:
   x=mix(mix(a,aa,k),mix(p0,p1,k),.61);room.face(add(x,(-.11,0,0)),add(x,(.11,0,0)),add(x,(.11,0,.08)),add(x,(-.11,0,.08)),c=(248,226,179),n=(0,-1,0))
  for k in [.20,.61]:
   x=mix(a,aa,k);y=mix(c,cc,k);room.rod(x,y,.025,.025,(143,171,182),4)
 b.mesh('glazed-upper-arcade',room);b.put('glazed-upper-arcade')
 # Lush islets with actual bank profiles and variegated overhanging lips.
 def ground(u,v):
  a=2*pi*u;rg=[(.86,-.82),(1.,-.42),(1.05,-.09),(1.01,.33),(.91,.63),(.75,.78),(.48,.88),(.20,.94),(.004,.96)]
  j=min(7,int(v*8));t=v*8-j;rad=rg[j][0]*(1-t)+rg[j+1][0]*t;h=rg[j][1]*(1-t)+rg[j+1][1]*t;rad*=1+.067*sin(3*a+.5)+.049*cos(5*a)
  p=(rad*cos(a),h,rad*sin(a));colors=[(65,81,61),(68,85,61),(77,101,46),(89,129,48),(105,149,50),(105,144,51),(100,141,48),(105,146,56),(105,145,56)]
  return p,mul(mix(colors[j],colors[j+1],t),.95+.075*cos(8*a)*sin(v*pi))
 g=Mesh();g.surface(ground,32,10,True);b.mesh('mossy-islet',g,'pearl','grass')
 for o in b.d['objects']:
  if o['instance']=='geo-sphere-grass-grass':o['instance']=b.known['mossy-islet'][2]
def orient_kiosk(b):
 # Three-quarter front turned into the walkway: sides/glass/controls rotate rigidly as one piece.
 p=(-1.322769,0,-2.591518);a=1.095
 for o in b.d['objects']:
  if not (o['id'].startswith(('fridge-','drink-','shelf-')) or o['instance']=='geo-vendor-detail'):continue
  x,y,z=sub(o['position'],p);o['position']=rounded(add(p,(cos(a)*x+sin(a)*z,y,-sin(a)*x+cos(a)*z)));r=o['rotation'];o['rotation']=yaw(2*math.atan2(r[1],r[3])+a)
def roof_details(b):
 b.d['objects']=[o for o in b.d['objects'] if o['instance']!='geo-morning-glories'];b.d['templates']=[t for t in b.d['templates'] if t['id']!='geo-morning-glories'];b.d['meshes']=[m for m in b.d['meshes'] if m['id']!='morning-glories']
 # A porcelain pavilion has recessed clerestory windows broken up by solid loadbearing piers, not continuous black stripes.
 nm='geo-streamline-pavilion';o=next(o for o in b.d['objects'] if o['instance']==nm);b.d['objects'].remove(o)
 b.put('streamline-pavilion',(-6.85,.06,-7.8),(1.31,1.49,1.28),.065)
 M=Mesh()
 def X(a,w,h):
  return(2.75*w*math.copysign(abs(cos(a))**.62,cos(a)),h,2.18*w*math.copysign(abs(sin(a))**.62,sin(a)))
 for j in range(10):
  aa=j*2*pi/10;ww=.034 if j%3==0 else .045;w=.995
  for h1,h2 in [(.315,1.4),(1.9,2.89)]:
   if h1<1 and .2<aa<2.8:continue
   def fn(u,v):
    a=aa+(u-.5)*ww*2;p=X(a,w,h1+(h2-h1)*v);return p,mix((188,204,212),(223,233,237),v)
   M.surface(fn,6,2)
   p=X(aa,1.014,h1+.07);q=X(aa,1.014,h2-.06);M.rod(p,q,.024,.019,(211,222,230),7)
 # Broad opaque white returns roll around the windows. Two large front window arcs are deeply recessed instead of vertical zebra casements.
 for a,beta in [(0.,.19),(.54,.88),(1.73,2.77),(3.12,4.19),(4.67,5.67),(5.98,2*pi)]:
  def fl(u,v):
   aa=a+(beta-a)*u;E=sin(pi*u)**.33;Y=1.91+.98*v;r=.965+.063*E*(.46+.54*sin(pi*v)**.35)
   return X(aa,r,Y),mix((199,214,224),(228,235,237),.11+.74*v+.13*E)
  M.surface(fl,7,3)
 # Window ribbons get finer horizontal sill lines and chrome base reveals.
 for h1,ww,col in [(.38,.985,(193,208,216)),(1.39,1.005,(217,232,236)),(1.98,.985,(164,186,201)),(2.865,1.01,(222,236,240))]:
  pp=[X(j*pi/30,ww,h1)for j in range(60)];band(M,pp,[(-.035,-.018),(-.035,.018),(.035,.018),(.035,-.018)],col,True)
 b.mesh('pavilion-casements',M);b.put('pavilion-casements',(-6.85,.06,-7.8),(1.31,1.49,1.28),.065)
 # Raised morning-glory flowers in front of actual intertwined stems, visibly blue/purple with five ground-color throat stripes.
 p=b.floor(.574,.565,.066);flowers=Mesh();stems=Mesh();R=random.Random(264)
 for j in range(13):
  a=j*2.4;h=R.uniform(.69,1.6);X0=R.uniform(-.49,.49);prev=(X0*.36,.04,.066)
  for k in range(8):
   t=(k+1)/8;pt=(X0*t+.075*sin(2*pi*t+a),h*t,.09+.072*cos(6*t+a));stems.rod(prev,pt,.013,.008,(99,124,61),4);prev=pt
 for j in range(37):
  x=R.uniform(-.64,.64);y=R.uniform(.12,1.63)
  if abs(x)>.50 and y>1.20:continue
  rad=R.uniform(.062,.124);ax=unit((R.uniform(-.65,.60),R.uniform(-.22,.52),1));u1=unit(cross((0,1,0),ax));v1=cross(ax,u1);ph=R.uniform(0,2*pi);P=(x,y,.27+R.uniform(-.01,.12))
  def fn(u,v):
   a=2*pi*u;rad2=rad*(.10+.91*v*v)*(.91+.09*cos(5*a+ph));pt=add(add(P,mul(ax,rad*(v*.91))),add(mul(u1,cos(a)*rad2),mul(v1,sin(a)*rad2)));edge=max(0,(v-.70)/.3);pt=add(pt,mul(ax,rad*.24*edge*cos(5*a+ph)));stripe=max(0,cos(a*5+ph))**7
   col=mix((244,222,168),(110+24*sin(j*2.4),133+16*sin(j),238+11*cos(j)),min(1,2*v));return pt,mix(col,(206,180,241),stripe*v*.56)
  flowers.surface(fn,12,3,True)
 b.mesh('living-vines',stems);b.put('living-vines',p,(1.17,1.07,1))
 b.mesh('glory-trumpets',flowers);b.put('glory-trumpets',p,(1.17,1.07,1))
 # Seam around the soft sculpted chaise, not a rectangular block.
 target=b.floor(.833,.636,.16);b.d['objects']=[o for o in b.d['objects'] if not(o['instance']=='geo-bevel-pearl-matte' and abs(o['position'][0]-target[0])<.001)]
 cushion=Mesh()
 def shape(u,v):
  a=u*2*pi;t=-1.55+3.1*v;rr=abs(cos(t))**.45;xx=math.copysign(abs(cos(a))**.70,cos(a));zz=math.copysign(abs(sin(a))**.70,sin(a));col=mix((144,170,184),(241,246,245),min(1,max(0,(v-.16)*2.3)));return (rr*xx,.21*math.copysign(abs(sin(t))**.72,sin(t)),rr*.43*zz),col
 cushion.surface(shape,28,8,True);b.mesh('resting-capsule',cushion);b.put('resting-capsule',add(target,(0,.034,0)),(.91,.85,.88),-.34)
def station_structure(b):
 # True thick primary structural arch, distinct from small canopy sash rails. Elliptical channel has a defined soffit.
 M=Mesh();nu=42;ns=14;rows=[]
 for j in range(nu+1):
  a=pi*j/nu;x=1.795*cos(a);y=1.26*sin(a);path=(x,y,0)
  tangent=unit((-1.795*sin(a),1.26*cos(a),0));radial=(tangent[1],-tangent[0],0);row=[]
  for k in range(ns):
   th=2*pi*k/ns;r=.152+.040*(1-sin(a));depth=.22
   N=unit(add(mul(radial,cos(th)),(0,0,sin(th))));p=add(path,add(mul(radial,r*cos(th)),(0,0,depth*sin(th))));c=mix((176,195,190),(242,245,238),.5+.5*cos(th));row.append(M.v(p,N,c))
  if rows:
   for k in range(ns):kk=(k+1)%ns;M.quad(rows[-1][k],rows[-1][kk],row[kk],row[k])
  rows.append(row)
 b.mesh('pearl-primary-rib',M,'pearl','matte')
 old=[o for o in b.d['objects']if o['id'].startswith('white-rib-')]
 for o in old:
  j=int(o['id'].split('-')[-1]);b.d['objects'].remove(o);x,y,z=o['position'];b.put('pearl-primary-rib',(x,2.51,z),(1,1,1 if j<5 else .84),id=o['id'])
 for o in b.d['objects']:
  if o['id'].startswith('pillar-') and not o['id'].startswith('pillar-shadow-'):
   o['size'][0]*=1.58 if o['id'].startswith('pillar-0-') else 1.44;o['size'][2]*=1.22
def curved_bench(b,p,sc):
 # Concrete is cast as radius-profiled three-dimensional members, rather than stacked boxes.
 M=Mesh()
 def swept(profile,xlo,xhi,base):
  n=14;rings=[]
  for j in range(n+1):
   t=j/n;ease=sin(pi*t)**.44;w=.84+.16*ease
   xx=xlo+(xhi-xlo)*t
   ring=[];ln=len(profile)
   for i,(y,z)in enumerate(profile):
    prev=profile[(i-1)%ln];nxt=profile[(i+1)%ln];dy=nxt[0]-prev[0];dz=nxt[1]-prev[1];N=unit(((2*t-1)*(1-ease)*.4,-dz,dy));col=mul(base,.91+.07*ease+.05*N[1]);ring.append(M.v((xx,y,z*w),N,col))
   if rings:
    for i in range(ln):k=(i+1)%ln;M.quad(rings[-1][i],rings[-1][k],ring[k],ring[i])
   rings.append(ring)
  for ring,nx in [(rings[0],-1),(rings[-1],1)]:
   center=[sum(M.p[i][k]for i in ring)/len(ring) for k in range(3)];ci=M.v(center,(nx,0,0),base)
   for i,k in enumerate(ring):M.ix.extend((ci,k,ring[(i+1)%len(ring)]))
 swept([(.49,-.36),(.56,-.36),(.60,-.26),(.584,-.11),(.569,.15),(.586,.28),(.57,.32),(.52,.35),(.46,.31),(.455,.22),(.46,-.27)],-.94,.94,(216,231,228))
 swept([(.62,-.33),(.685,-.36),(1.00,-.409),(1.09,-.39),(1.108,-.349),(1.098,-.264),(1.06,-.230),(.71,-.192),(.60,-.21)],-.92,.92,(208,222,220))
 for x in [-.79,.79]:
  # Tapered side cheek transforms to a grounded foot. Rear supports carry the padded upright.
  swept([(-.025,-.28),(-.025,.265),(.095,.241),(.496,.294),(.524,-.263),(.442,-.26),(.092,-.214)],x-.075,x+.075,(168,188,185))
  M.rod((x,.43,-.23),(x,.77,-.28),.043,.037,(113,142,143),7)
 b.mesh('cast-overlook-seat',M);b.put('cast-overlook-seat',p,(sc,sc,sc),-.63)
def stream_span(b):
 path=[];tans=[];starts=[(.406,.555),(.694,.648),(.890,.862)]
 for j in range(101):
  t=j/100;s=1-t;uv=add(add(mul(starts[0],s*s),mul(starts[1],2*t*s)),mul(starts[2],t*t))
  p=b.floor(*uv,.225);path.append((p[0],.225+.88*t*s,p[2]))
 D=[0.]
 for j in range(100):D.append(D[-1]+math.dist(path[j],path[j+1]))
 k=12;M=Mesh();rows=[]
 for j,p in enumerate(path):
  tg=unit(sub(path[min(100,j+1)],path[max(0,j-1)]));side=unit((tg[2],0,-tg[0]));width=.99*(1-.13*sin(pi*j/100));edge=min(D[j],D[-1]-D[j]);cap=min(1,max(.016,sqrt(max(0,1-max(0,1-edge/.56)**2))))
  ring=[]
  for w,h,nv,tc in [(-.99,-.021,-.2,(142,174,195)),(-.98,.029,.3,(181,198,210)),(-.92,.089,.7,(217,222,232)),(-.69,.132,.93,(235,231,237)),(0,.144,1.,(238,233,238)),(.69,.132,.93,(233,230,236)),(.92,.089,.70,(210,220,231)),(.98,.029,.3,(177,197,212)),(.99,-.021,-.2,(132,161,181)),(.93,-.095,-.77,(101,141,167)),(-.93,-.095,-.77,(119,155,177))]:
   wc=w*width*cap;pt=add(add(p,mul(side,wc)),(0,h*cap+.015*(cap-1),0));n=unit(add((0,nv,0),mul(side,math.copysign(sqrt(max(0,1-nv*nv)),w or 1))));ring.append(M.v(pt,n,tc))
  if rows:
   for k in range(len(ring)):l=(k+1)%len(ring);M.quad(rows[-1][k],ring[k],ring[l],rows[-1][l])
  rows.append(ring)
 b.mesh('bullnose-bridge',M,'pearl','matte');b.d['templates'][-1]['surface_roughness']=.27;b.put('bullnose-bridge')
def verge_plants(b):
 # Bamboo has distinct jointed, tapered sprays where the formerly bare sticks met sunlight.
 S=Mesh();R=random.Random(719)
 for o in b.d['objects']:
  if not o['id'].startswith('bamboo-shaft'):continue
  x,y,z=o['position'];h=o['size'][1]
  for k in range(3):
   a=R.random()*2*pi;hh=y+(.15+.14*k)*h;w=R.uniform(.105,.24);y1=hh+R.uniform(.08,.23);p=(x,hh,z);q=(x+w*cos(a),y1,z+w*sin(a));S.rod(p,q,.006,.003,(108,125,61),3)
   for j in range(6):
    L=R.uniform(.085,.18);ang=a+(-1 if j%2 else 1)*R.uniform(.42,1.08);base=mix(p,q,.16+j*.15);peak=add(base,(cos(ang)*L*.57,-.012,sin(ang)*L*.57));sd=mul((-sin(ang),.16,cos(ang)),R.uniform(.014,.022));tip=add(base,(L*cos(ang),-.045-R.uniform(0,.06),L*sin(ang)));N=unit((.24*cos(ang),.91,.22*sin(ang)));S.face(base,sub(peak,sd),tip,add(peak,sd),c=R.choice([(98,143,58),(109,158,58),(139,164,70),(75,121,45)]),n=N)
 b.mesh('green-bamboo-leaves',S);b.put('green-bamboo-leaves')
 # Real physical ridge with low tree-line rising rightwards, visible beyond rail without any billboard.
 G=Mesh();tall=[]
 for j in range(72):
  u=.45+j*.0103;v=.423-.094*max(0,u-.60)+.011*sin(10.6*u)+.005*sin(43*u);dist=49+5*cos(u*6.2);crest=b.sight(u,v,dist);near=add(crest,(0,-2.5,8));behind=add(crest,(0,-1.8,-4.5));low=add(near,(0,-3.9,0))
  if j:
   color=mul((106,145,91),.87+.09*sin(j*.17));G.face(crest,near,old[1],old[0],c=color,n=(0,.75,.43));G.face(near,low,old[3],old[1],c=(99,146,70),n=(0,.72,.46));G.face(old[0],old[2],behind,crest,c=(94,133,88),n=(0,.81,-.43))
  if j%3==0:tall.append(crest)
  old=(crest,near,behind,low)
 b.mesh('distant-forested-shoulder',G);b.put('distant-forested-shoulder')
 for j,p in enumerate(tall):
  w=R.uniform(.88,1.85);b.put('laurel',add(p,(0,.14,0)),(w,R.uniform(.26,.52),w*.84),j*.72)
