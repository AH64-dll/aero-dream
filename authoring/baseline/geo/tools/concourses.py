from geometry_kit import *
def apply(b):
 # Two inward-facing retail wings meet at a receding corner; replace the old ring rather than piling more facades on it.
 remove={'geo-round-gallery','geo-clerestory-bands','geo-glazed-upper-arcade','geo-shop0','geo-shop1','geo-shop2','geo-tube-ceramic-matte'}
 b.d['objects']=[o for o in b.d['objects'] if o['instance'] not in remove]
 M=Mesh();jamb=Mesh();goods=Mesh();r=random.Random(269)
 for sx in [-1,0,1]:
  if sx<0:
   us=[-.105,.549];ds=[21.4,35.6];ends=[[-.014,.145,.325,.507],[.222,.291,.362,.457]];nbays=7
  elif sx==0:
   us=[.549,.612];ds=[35.6,35.1];ends=[[.222,.291,.362,.457],[.205,.287,.370,.461]];nbays=2
  else:
   us=[.612,1.085];ds=[35.1,21.2];ends=[[.205,.287,.370,.461],[.003,.189,.365,.529]];nbays=6
  # Parametrize along physical wall length, not uniform screen-space cells (perspective slows distant rhythm).
  def p(t,l):
   lv=int(min(l,2.999));part=l-lv
   u=us[0]*(1-t)+us[1]*t;v0=ends[0][lv]*(1-t)+ends[1][lv]*t;v1=ends[0][lv+1]*(1-t)+ends[1][lv+1]*t;z=1/((1-t)/ds[0]+t/ds[1]);return b.sight(u,v0*(1-part)+v1*part,z)
  direction=unit(sub(p(1,1.2),p(0,1.2)));normal=unit(cross((0,1,0),direction));e=b.d['camera']['eye'];front=unit(sub(e,p(.5,1.2)))
  if dot(normal,front)<0:normal=mul(normal,-1)
  def off(pt,w):return add(pt,mul(normal,w))
  def face(m,a,b,c,d,color,n=None):m.face(a,b,c,d,c=color,n=n or normal)
  for lev in range(4):
   # Physically swept chubby ceramic spandrels with highlight strip and darker rolled underside.
   path=[off(p(t/15,lev),.16)for t in range(16)]
   band(M,path,[(-.30,-.13),(-.32,.085),(-.22,.19),(.03,.22),(.36,.17),(.50,.07),(.48,-.07),(.34,-.17),(-.22,-.16)],(206,219,228))
   if lev<3:
    for t in [j/8 for j in range(9)]:
     a=off(p(t,lev),.30);M.rod(add(a,(0,.20,0)),add(a,(0,.49,0)),.021,.019,(155,177,195),5)
    band(M,[add(off(q,.13),(0,.50,0))for q in path],[(-.035,-.018),(-.02,.025),(.02,.025),(.035,-.018)],(188,210,224))
  for j in range(nbays):
   u=j/nbays;v=(j+1)/nbays;A=p(u,3);B=p(v,3);floorA=(A[0],-.45,A[2]);floorB=(B[0],-.45,B[2])
   face(M,A,B,floorB,floorA,(134,166,166))
  for lev in range(3):
   for j in range(nbays):
    # Uniform screen spacing would lead rows of cloned windows. Use optical-depth-derived spacing.
    # More walk bays are seen squeezed together toward the corner.
    def t(k):
     a=k/nbays
     return a**(.84 if sx<0 else 1.22)
    a0=t(j);a1=t(j+1);mid=(a0+a1)*.5
    UL=off(p(a0,lev+.10),-.16);UR=off(p(a1,lev+.10),-.16);LL=off(p(a0,lev+.91),-.16);LR=off(p(a1,lev+.91),-.16)
    # Real recess/back wall, two deep side piers and a shallow shadowed soffit.
    d=1.25+.35*((j+lev)%3);bul=off(UL,-d);bur=off(UR,-d);bll=off(LL,-d);blr=off(LR,-d)
    col=r.choice([(132,117,110),(136,147,152),(174,154,126),(115,142,144),(166,133,113)])
    face(M,bul,bur,blr,bll,col);face(M,UL,UR,bur,bul,(143,161,180),(0,-1,0));face(M,LL,LR,blr,bll,(179,183,177),(0,1,0))
    face(M,UL,mix(UL,UR,.12),mix(LL,LR,.12),LL,(162,182,199))
    # Variable furnishing and discreet warm interior light that reads behind the sheltered arcade.
    for k in range(3):
     a=.19+k*.28+r.uniform(-.035,.035);pt=mix(mix(bll,blr,a),mix(bul,bur,a),.33);pt=off(pt,.3)
     wing=mul(direction,.18+.07*((k+j)%2));top=(0,.32,0);face(M,sub(pt,wing),add(pt,wing),add(add(pt,wing),top),add(sub(pt,wing),top),r.choice([(225,183,111),(197,156,122),(163,175,154),(207,201,165)]))
    # A few real stocked stores behind the glazing, with three-quarter furniture, shelf returns and back-lit pictograms.
    if sx and ((lev==1 and j in (1,3,5)) or (lev==2 and j in (0,2,4))):
     WW=math.dist(LL,LR); hh=math.dist(UL,LL)
     def at(x,y,z):
      return off(mix(mix(LL,LR,x),mix(UL,UR,x),y),z)
     def stockbox(x0,x1,y0,y1,z0,z1,col):
      aa,bb,cc,dd=at(x0,y0,z1),at(x1,y0,z1),at(x1,y1,z1),at(x0,y1,z1)
      aa0,bb0,cc0,dd0=at(x0,y0,z0),at(x1,y0,z0),at(x1,y1,z0),at(x0,y1,z0)
      face(goods,aa,bb,cc,dd,col);face(goods,dd,cc,cc0,dd0,mul(col,1.09),(0,1,0))
      face(goods,bb,bb0,cc0,cc,mul(col,.86),direction);face(goods,aa0,aa,dd,dd0,mul(col,.9),mul(direction,-1))
     # Shop shelves are not floating pale cards: three sides plus colored packages, books, glossy ceramic and folded cloth.
     for shelf in range(2):
      base=.15+.25*shelf
      stockbox(.18,.82,base,base+.035,-d+.07,-d+.46,(124,105,78))
      for g0 in range(4):
       x=.21+.15*g0;hh1=.075+.09*((j+g0+lev+shelf)%4)/3
       col=[(201,122,91),(191,175,114),(129,158,149),(198,169,151),(81,117,139)][(j+g0+shelf*2)%5]
       stockbox(x,x+.072+.012*(g0%2),base+.035,base+.035+hh1,-d+.11,-d+.38,col)
     if j in (1,4,5):
      # Asymmetric train/cafe-style sign with a compact dark wood rim and individual mint/linen light bars.
      stockbox(.30,.79,.73,.88,-.36,-.16,(75,104,113))
      for f0 in range(5):
       q=.34+.081*f0;hh1=.13 if f0 in (0,3)else .09
       aa,bb,cc,dd=at(q,.76,-.13),at(q+.044,.76,-.13),at(q+.044,.76+hh1,-.13),at(q,.76+hh1,-.13)
       face(jamb,aa,bb,cc,dd,(220,232,195)if (lev+j)%2 else(255,220,153))
    for f in [.18,.76]:
     q=mix(mix(UL,UR,f),mix(bul,bur,f),.60);sd=mul(direction,.20);D=mul(normal,.095);face(jamb,sub(q,sd),add(q,sd),add(add(q,sd),D),add(sub(q,sd),D),(250,230,185),(0,-1,0))
    for f in [.12,.82]:
     q=mix(UL,UR,f);r1=mix(LL,LR,f);M.rod(q,r1,.027,.027,(143,168,184),5)
 b.mesh('recessed-shop-fixtures',goods);b.put('recessed-shop-fixtures');b.mesh('courtyard-concourse',M);b.put('courtyard-concourse');b.mesh('shop-lights',jamb);b.put('shop-lights')

def gardens(b):
 # Low, spreading, trained lakeside trees flank the pavilion as distinct sculptural silhouettes.
 twigs=Mesh()
 for i,(u,v,h,w) in enumerate([(.067,.531,3.37,2.44),(.842,.535,3.21,2.28),(.611,.502,2.38,1.45),(.970,.609,2.60,2.28),(.013,.590,2.03,1.61)]):
  base=b.floor(u,v,.16)
  # Keep trees at the same depth interval as the pod, never beyond the retail walls.
  ray=b.ray(u,v)[1];dist=math.dist(base,b.d['camera']['eye'])
  if dist>18.5:base=b.sight(u,v,18.5);base=(base[0],.16,base[2])
  b.prim('sphere','ridge',(base[0],.01,base[2]),(w*1.20,.45,w*.83),'grass')
  stem=[base,add(base,(.10,h*.24,0)),add(base,(-.16,h*.47,.04)),add(base,(.11,h*.69,-.02))]
  for j in range(3):twigs.rod(stem[j],stem[j+1],.115-.023*j,.098-.02*j,(78,89,58),7)
  for j in range(10):
   a=j*2.4;sp=w*(.24+.23*sin(.71*j+.8));start=stem[2 if j%3 else 1]
   end=add(base,(w*.43*cos(a),h*(.56+.034*j),w*.28*sin(a)));twigs.rod(start,end,.054,.016,(85,97,61),6)
   end2=add(end,(.31*cos(a),.22,.32*sin(a)));twigs.rod(end,end2,.022,.01,(92,101,67),4)
   b.put('atr-leaves',end2,(sp,.32+.047*(j%3),w*.29),a)
 b.mesh('garden-boughs',twigs);b.put('garden-boughs')
def bonsai(b):
 # Each pad has a family of flat, asymmetric leaf sprays instead of one canopy blob per trunk.
 b.d['objects']=[o for o in b.d['objects'] if o['instance']not in {'geo-atr-leaves','geo-tube-bark-fur','geo-garden-boughs'}]
 wood=Mesh();R=random.Random(902);e=b.d['camera']['eye'];f=unit(sub(b.d['camera']['target'],e))
 for idx,(u,v,dist,pads)in enumerate([
 (.815,.545,18,[(.739,.420,.072),(.838,.406,.083),(.922,.373,.083),(.900,.398,.12),(.945,.429,.082),(.799,.457,.063)]),
 (.026,.55,17,[(.012,.381,.081),(.076,.398,.070),(.119,.420,.075),(.079,.450,.085),(-.012,.439,.083)]),
 (.621,.524,20,[(.611,.442,.043),(.640,.434,.054),(.673,.456,.060)]),
 (.994,.650,9.7,[(.941,.549,.074),(1.011,.533,.103),(.991,.592,.088),(.936,.579,.050)]),
 (.037,.620,9.9,[(.026,.557,.044),(.005,.566,.058),(.051,.584,.046)])]):
  E,ray=b.ray(u,v);g=(.14-e[1])/ray[1];D=min(g,dist);base=b.sight(u,v,D);base=(base[0],.12,base[2]);systemD=dot(sub(base,e),f)
  # A real planted mound under every trunk and more generous surrounding foliage at bank level.
  b.prim('sphere','ridge',(base[0],-.085,base[2]),(systemD*.17,.55,systemD*.13),'grass')
  for jj in range(5):
   a=jj*2.4;q=add(base,(systemD*.044*cos(a),.17+.10*sin(a),systemD*.034*sin(a)));b.put('atr-leaves',q,(systemD*.045,.28,systemD*.036),a)
  mid=add(base,(.15,1.10,.05));el=add(base,(-.30,1.78,-.10));wood.rod(base,mid,.13,.090,(73,79,49),8);wood.rod(mid,el,.088,.068,(77,80,47),7)
  for j,(xx,yy,w)in enumerate(pads):
   p=b.sight(xx,yy,systemD+R.uniform(-.48,.42));start=mid if j%3 else el;knee=mix(start,p,.62);knee=(knee[0],knee[1]-.14,knee[2]);wood.rod(start,knee,.070,.032,(85,87,53),7);wood.rod(knee,p,.035,.013,(90,94,54),5)
   # Screen extents guide meters; actual leaves exist around all sides so oblique views hold up.
   wd=systemD*1.32*w
   for h in range(8):
    a=2.4*h;r=R.uniform(.25,.61);pos=add(p,(wd*r*cos(a),wd*R.uniform(-.06,.10),wd*.42*sin(a)));b.put('atr-leaves',pos,(wd*.54,wd*(.22 if not idx else .29),wd*.44),a)
 b.mesh('shaped-bonsai-trees',wood);b.put('shaped-bonsai-trees')
