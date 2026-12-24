"""Accompany the architecture with fully modeled wet-land plants and roof garden arrangements.
All plants are curved geometry with per-vertex color, not cards/textures extracted from the source movie.
"""
from geometry_kit import *
def blade(m,base,q,length,width,rise,droop,col,cup=.25):
 D=(cos(q),0,sin(q));S=(-D[2],0,D[0]);old=None
 for j in range(7):
  t=j/6;v=sin(pi*t)**.74;w=max(.003,v)*width;ctr=add(base,add(mul(D,length*t),(0,rise*sin(t*pi*.67)-droop*t*t,0)))
  c=mul(col,.72+.34*t);nx=unit((-rise*.32*D[0]+.13*S[0],1.,-rise*.32*D[2]+.13*S[2]))
  ridge=add(ctr,(0,w*cup,0));pairs=[m.v(add(ctr,mul(S,-w)),nx,mul(c,.82)),m.v(ridge,nx,mix(c,(173,192,105),.28)),m.v(add(ctr,mul(S,w)),nx,c)]
  if old:m.quad(old[0],pairs[0],pairs[1],old[1]);m.quad(old[1],pairs[1],pairs[2],old[2])
  old=pairs
def border():
 m=Mesh();r=random.Random(250)
 # Tufted Carex, bluish iris and flat marbled elephant-ear foliage at multiple heights.
 for i in range(30):
  q=r.random()*2*pi;off=r.uniform(0,.53);st=(off*cos(q),r.uniform(.0,.04),off*sin(q));qq=q+r.uniform(-.76,.76)
  size=r.uniform(.16,.53);c=r.choice([(80,120,43),(103,152,55),(59,109,59),(136,164,77),(72,135,67)])
  blade(m,st,qq,size,r.uniform(.020,.055),r.uniform(.19,.54),r.uniform(.09,.37),c)
 for i in range(9):
  q=i*2.4;st=(.31*cos(q),.03,.29*sin(q));blade(m,st,q,.34,.113,.33,.14,(88+i*3,145+i*2,75),.6)
 return m
def wetstone():
 m=Mesh()
 def sculpt(u,v):
  a=2*pi*u;t=(v-.5)*pi;w=cos(t)*(.96+.11*sin(3*a+.4)*cos(t)+.05*sin(7*a+v))
  p=(w*cos(a),sin(t)*.62+.045*sin(4*a)*cos(t),w*sin(a))
  c=mix((93,105,87),(173,178,147),max(0,min(1,(v-.22)*2.4)));return p,mul(c,.90+.09*cos(a*5+t)*cos(t))
 m.surface(sculpt,15,6,True);return m
def atrium(b):
 b.mesh('wetland-sedge',border());b.mesh('waterworn-moss-stone',wetstone(),'pearl','matte');rng=random.Random(373)
 patches=[o for o in b.d['objects']if o.get('instance')=='geo-mossy-islet']
 for j,o in enumerate(patches):
  p=o['position'];sx,sy,sz=o['size']
  # Real interrupted little creeks/rock outcrops break the perfect elliptical green rim. Leave stepping-stone approach open.
  for q in range(12):
   a=q*2.40+.62*j;rad=rng.uniform(.51,.91);x=p[0]+sx*.5*rad*cos(a);z=p[2]+sz*.5*rad*sin(a);h=p[1]+(.14 if rad>.78 else .245)
   near=j in (0,1)
   if not near or q%4!=0:
    sc=rng.uniform(.36,.72) if near else rng.uniform(.78,1.59)
    b.put('wetland-sedge',(x,h,z),(sc,sc*rng.uniform(.82,1.30),sc),rng.random()*6)
   if q%2==1:
    x=p[0]+sx*.48*cos(a);z=p[2]+sz*.48*sin(a);sc=rng.uniform(.15,.30)
    b.put('waterworn-moss-stone',(x,p[1]+.013,z),(sc*1.22,sc*.70,sc),a)
 for k,(u,v,w)in enumerate([(.527,.518,.75),(.655,.519,.82),(.719,.534,.80),(.585,.501,.66),(.047,.551,1.05),(.893,.561,.68)]):
  D=min(19.5,14.5+k*.5);p=b.sight(u,v,D);p=(p[0],.075,p[2]);b.put('waterworn-moss-stone',p,(w*1.24,.4,w),k)
  for z in range(3):
   R=.29;point=add(p,(R*cos(2*z),.23,R*sin(2*z)));b.put('wetland-sedge',point,(w,w*(1.1+.24*z),w),k+z)
def bamboo():
 # A non-spherical spray: true tapered twigs support long, folded bamboo blades.
 m=Mesh();r=random.Random(565);origin=(0,0,0)
 for j in range(7):
  q=j*2.4;L=r.uniform(.30,.58);end=(cos(q)*L,r.uniform(.16,.53),sin(q)*L);m.rod(origin,end,.017,.005,(110,133,57),5)
  for k in range(5):
   x=(k+1)/6.;st=mix(origin,end,x);qq=q+(.69 if k%2 else -.88)+r.uniform(-.25,.25)
   blade(m,st,qq,r.uniform(.22,.45),r.uniform(.023,.043),r.uniform(.07,.22),r.uniform(.13,.29),r.choice([(94,148,59),(130,170,67),(64,126,62),(106,165,50)]),.50)
 return m
def vine():
 m=Mesh();r=random.Random(42)
 for i in range(13):
  q=i*2.4+.19;st=(r.uniform(-.13,.12),r.uniform(-.16,.13),r.uniform(-.13,.13));blade(m,st,q,r.uniform(.14,.24),r.uniform(.064,.105),.115,.185,r.choice([(54,116,51),(71,138,63),(96,152,55),(91,161,74)]),.58)
 return m
def potmesh():
 m=Mesh()
 def item(u,v):
  rad=[.58,.66,.70,.79,.83,.86,.87,.87,.79,.76];y=[0,.05,.18,.67,.78,.80,.91,.96,.96,.78]
  t=v*9;k=min(8,int(t));t-=k;r=rad[k]*(1-t)+rad[k+1]*t;h=y[k]*(1-t)+y[k+1]*t;a=u*2*pi;col=mix((55,75,62),(149,158,114),.70*h+.12*cos(a+.7));return (cos(a)*r,h,sin(a)*r),col
 m.surface(item,20,10,True);return m
def roof(b):
 b.mesh('balcony-bamboo-spray',bamboo());b.mesh('balcony-border-sedge',border());b.mesh('heartleaf-vine',vine());b.mesh('glazed-garden-tub',potmesh(),'pearl','matte')
 # Replace the isolated stick/ball plants, not the established trellis geometry or hero actors.
 b.d['objects']=[o for o in b.d['objects']if o['instance']not in {'geo-roof-leaves','geo-tube-bark-matte','geo-tube-olive-matte'}]
 bough=Mesh();rng=random.Random(426)
 for j,(u,v,start,wd,ht)in enumerate([(.012,.667,.057,.575,3.05),(.339,.475,.055,.69,1.49)]):
  p=b.floor(u,v,start);b.put('glazed-garden-tub',p,(wd,wd*.94,wd),j)
  for k in range(7 if j==0 else 5):
   a=k*2.399;h=ht*(.75+.25*rng.random());dp=wd*(.18+.48*rng.random());end=add(p,(cos(a)*dp,h+wd*.54,sin(a)*dp))
   stem=add(p,(wd*.22*cos(a),wd*.66,wd*.21*sin(a)));bough.rod(stem,end,wd*.031,wd*.015,(116,143,71),6)
   for l in range(4 if j==0 else 3):
    t=.27+.20*l;st=mix(stem,end,t);q=a+l*1.56;reach=(.64 if j==0 else .47)*(.44+.53*sin(t*pi));
    tip=add(st,(cos(q)*reach,.15,sin(q)*reach));bough.rod(st,tip,.024,.007,(98,134,64),5)
    sc=(.70 if j==0 else .59)*(1-.26*(t-.54));b.put('balcony-bamboo-spray',tip,(sc,sc*1.08,sc),q)
    if j==0:
     b.put('balcony-bamboo-spray',mix(st,tip,.36),(sc*.87,sc*1.02,sc*.91),q+.69);b.put('balcony-bamboo-spray',add(tip,(.09,.07,.10)),(sc*.97,sc*1.18,sc*.98),q+1.34)
 b.mesh('garden-bamboo-stems',bough);b.put('garden-bamboo-stems')
 for u,v,size in [(.625,.58,.42),(.652,.568,.50),(.677,.575,.39),(.128,.493,.57),(.16,.485,.42)]:
  p=b.floor(u,v,.067);b.put('balcony-border-sedge',p,(size*.82,size*.49,size),u*6)
 for z in range(5):
  p=b.floor(.956+.032*cos(z*2.4),.713+.028*sin(z*2.4),.064);b.put('balcony-border-sedge',p,(.47,.76,.48),z*2.4)
 # Heart-shaped leaves in loose dense triangles, and drooping tendrils spilling around the diamond frame.
 p=b.floor(.574,.565,.066)
 for j in range(38):
  t=(j+.5)/38;Y=.12+1.45*t;W=.61*(1-.25*t);q=2.4*j
  x=W*cos(q)*(.42+.58*rng.random());p0=add(p,(x,Y,.10+((j*17)%8)*.029));sc=rng.uniform(.64,1.17)
  b.put('heartleaf-vine',p0,(sc,sc*.92,sc),q)
def parapet(b):
 old={'geo-rail-profiles','geo-box-aqua-glass'}
 b.d['objects']=[o for o in b.d['objects']if o.get('instance')not in old]
 M=Mesh();panel=Mesh();face=Mesh();back=Mesh()
 # Reference features a substantial laminated curb, recessed cyan lites and rounded chrome rails. The
 # center of each pane is physically separate, transmissive glass. Only the solid lower shoe is opaque.
 lo=b.floor(.245,.457,.065);hi=b.floor(1.14,.652,.065)
 # Radius at the first corner (pool side); long straight open prospect beyond.
 path=[mix(lo,hi,z/8) for z in range(9)]
 def point(v,h):return (v[0],v[1]+h*1.46,v[2])
 for i in range(8):
  A,B=path[i:i+2];u=unit(sub(B,A));a=add(A,mul(u,.045));c=add(B,mul(u,-.045))
  # True powder-coated structural base and stainless rail cap; very slight green glass edge.
  band(M,[point(a,.025),point(c,.025)],[(-.13,-.13),(-.15,.04),(-.12,.13),(.09,.13),(.14,.09),(.13,-.12)],(129,157,140))
  band(M,[point(a,.16),point(c,.16)],[(-.073,-.033),(-.069,.029),(.064,.033),(.075,-.032)],(179,196,196))
  M.rod(point(a,.85),point(c,.85),.041,.041,(183,215,228),8)
  M.rod(point(a,.81),point(c,.81),.018,.018,(199,221,227),8)
  pt=point(A,.13);M.rod(pt,point(A,.89),.045,.04,(154,194,204),8)
  # A fritted stripe (a real pale silica/ceramic interlayer in the bottom ~third) stops the fence reading as a wire.
  n=unit(cross((0,1,0),u));E=b.d['camera']['eye']
  if dot(n,sub(E,A))<0:n=mul(n,-1)
  for a1,a2,ca,cb in [(.17,.29,(161,194,213),(183,209,226)),(.29,.40,(183,209,226),(203,222,236))]:
   aa,bb,cc,dd=point(a,a1),point(c,a1),point(c,a2),point(a,a2);n1=back.v(aa,n,ca);n2=back.v(bb,n,ca);n3=back.v(cc,n,cb);n4=back.v(dd,n,cb);back.quad(n1,n2,n3,n4)
  aa,bb,cc,dd=[add(P,mul(n,.009))for P in (point(a,.18),point(c,.18),point(c,.805),point(a,.805))];panel.face(aa,bb,cc,dd,c=(139,205,223),n=n)
 b.mesh('aluminium-sill-and-rails',M,'pearl','pearlescent');b.put('aluminium-sill-and-rails');b.mesh('glazed-ceramic-frit',back,'pearl','matte');b.put('glazed-ceramic-frit')
 b.mesh('skyline-glass-panel',panel,'glass','opal-glass');b.put('skyline-glass-panel')
def porch(b):
 M=Mesh();N=Mesh();W=Mesh()
 def e(a,k,y):return(2.75*k*math.copysign(abs(cos(a))**.62,cos(a)),y,2.18*k*math.copysign(abs(sin(a))**.62,sin(a)))
 # Upper storey overhang actually shelters an inhabitable first-floor veranda, not opaque strips.
 for z in range(48):
  a=z*2*pi/48;n=(z+1)*2*pi/48
  M.face(e(a,1.003,1.385),e(n,1.003,1.385),e(n,.67,1.385),e(a,.67,1.385),c=(160,181,194),n=(0,-1,0))
  M.face(e(a,1.04,.342),e(n,1.04,.342),e(n,.66,.342),e(a,.66,.342),c=(227,223,213),n=(0,1,0))
 for j in range(7):
  q=.025+j*.35;pp=e(q,.72,.39);pq=e(q,.72,1.352);M.rod(pp,pq,.031,.024,(111,151,169),7)
 for a in [.18,1.92]:
  pp=e(a,.971,.345);pq=e(a,.971,1.39);M.rod(pp,pq,.1,.09,(211,223,227),12)
 # Modular pale loungers with back rests at the shaded edge of the balcony and a low timber table.
 for j,a in enumerate((.51,.84,1.13,1.45)):
  pp=e(a,.873,.44);M.box(pp,(.26,.08,.27),(219,226,219));M.box(add(pp,(0,.12,-.102)),(.25,.22,.050),(190,205,204))
  for x in (-.089,.089):
   for z in (-.089,.089):M.rod(add(pp,(x,-.096,z)),add(pp,(x,-.04,z)),.014,.014,(98,117,124),4)
 for a in (.67,1.28):
  pp=e(a,.88,.576);M.box(pp,(.19,.037,.21),(161,130,91));M.rod(add(pp,(0,-.23,0)),pp,.019,.015,(102,117,131),5)
 b.mesh('covered-veranda',M);b.put('covered-veranda',(-6.85,.06,-7.8),(1.31,1.49,1.28),.065)
def vault(b):
 # Two orthogonally receding clerestory perimeters, with a curved glass kick and double stainless gutter.
 # Roof and fascias are genuine volume: camera translations expose their coved soffits and separate ribs.
 edge=Mesh();strip=Mesh();rails=Mesh();frost=Mesh();clear=Mesh()
 paths=[([(-.145,-.025),(.12,.076),(.32,.109),(.47,.151),(.553,.214)],[18,21,26,31,36]),([(.553,.214),(.64,.148),(.755,.102),(.94,.037),(1.13,-.088)],[36,32,27,20,16])]
 for pts,ds in paths:
  pts=[b.sight(*uv,D)for uv,D in zip(pts,ds)]
  def P(s):
   f=s*4;i=min(3,int(f));t=f-i;p0,p1,p2,p3=pts[max(0,i-1)],pts[i],pts[i+1],pts[min(i+2,4)]
   return [(.5*((2*p1[j])+(-p0[j]+p2[j])*t+(2*p0[j]-5*p1[j]+4*p2[j]-p3[j])*t*t+(-p0[j]+3*p1[j]-3*p2[j]+p3[j])*t*t*t)) for j in range(3)]
  path=[P(i/38)for i in range(39)]
  band(edge,path,[(-.38,-.27),(-.52,-.16),(-.55,.07),(-.42,.26),(-.20,.35),(.33,.34),(.46,.22),(.43,.08),(.16,-.08),(-.18,-.22)],(205,228,235))
  band(strip,[add(p,(0,.34,0))for p in path],[(-.33,-.034),(-.36,.052),(-.24,.104),(.24,.101),(.29,.037),(.28,-.025)],(191,222,241))
  # A continuous barrel of real insulating glass runs up from the eaves; no unsupported poles ending in the sky.
  # The near ends extend behind/above the camera. Alternating clear laminated and low-e glazing admits bright sky.
  def panelpoint(s,t):
   a=P(s);view=b.d['camera']['eye'];along=unit((view[0]-a[0],0,view[2]-a[2]));ww=.52+.48*sin(t*pi*.5)
   return add(a,add(mul(along,8.8*t),(0,1.0*t+5.4*sin(t*pi*.42),0)))
  for i in range(12):
   frac=i/11;desc=[panelpoint(frac,j/16)for j in range(17)]
   band(rails,desc,[(-.045,-.055),(-.070,-.006),(-.059,.041),(-.026,.069),(.048,.065),(.069,.013),(.056,-.032)],(176,198,218))
  for t in [.16,.33,.52,.72,.93]:
   band(rails,[panelpoint(s/22,t)for s in range(23)],[(-.029,-.024),(-.028,.034),(.033,.038),(.037,-.018)],(173,197,216))
  for ix in range(11):
   for iy in range(6):
    u1,u2=(ix+.006)/11.,(ix+.994)/11.;v1,v2=(iy+.006)/6.,(iy+.994)/6.
    pane=frost if ((ix*7+iy*5)%9)<4 else clear
    for h1 in range(2):
     a=u1+(u2-u1)*h1/2;a1=u1+(u2-u1)*(h1+1)/2
     for k1 in range(2):
      z=v1+(v2-v1)*k1/2;z1=v1+(v2-v1)*(k1+1)/2
      p0,q,rr,ss=[add(panelpoint(x,y),(0,.055,0))for x,y in ((a,z),(a1,z),(a1,z1),(a,z1))]
      nn=unit(cross(sub(q,p0),sub(ss,p0)));nn=mul(nn,-1)if nn[1]>0 else nn
      pane.face(p0,q,rr,ss,c=(157,202,243)if pane==frost else(184,223,249),n=nn)
 b.mesh('vaulted-clerestory-lip',edge,'pearl','pearlescent');b.put('vaulted-clerestory-lip')
 b.mesh('vaulted-prismatic-trim',strip,'pearl','metal');b.put('vaulted-prismatic-trim')
 b.mesh('vaulted-principal-ribs',rails,'pearl','matte');b.put('vaulted-principal-ribs')
 b.mesh('vaulted-laminated-glass',frost,'glass','opal-glass');b.put('vaulted-laminated-glass')
 b.mesh('vaulted-clear-glass',clear,'glass','glass');b.put('vaulted-clear-glass')
