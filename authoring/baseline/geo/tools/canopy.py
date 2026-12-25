"""Parametric branching sprays with actual two-sided colored leaf blades."""
from geometry_kit import *
def crown(seed):
 R=random.Random(seed);m=Mesh();origin=(0.,-.52,0.)
 for j in range(18):
  a=j*2.4;v=R.uniform(-.20,.85);rad=.70*max(.32,1.0-abs(v)*.42)*R.uniform(.65,1.07)
  p=(rad*cos(a),v,rad*sin(a));m.rod(origin,p,.026,.007,(66,71,37),5)
  for k in range(9):
   aa=a+R.uniform(-1.35,1.35);end=add(p,(R.uniform(.08,.28)*cos(aa),R.uniform(-.19,.24),R.uniform(.08,.28)*sin(aa)));m.rod(mix(p,origin,.17),end,.009,.0025,(84,98,45),3)
   # Interlocking sprays; interior leaves darker even without post AO, broad facets occur only on individual blades.
   for l in range(5):
    t=.06+.20*l;base=mix(p,end,t);q=aa+(-1 if l%2 else 1)*.95+R.uniform(-.4,.4);L=R.uniform(.105,.25);w=R.uniform(.045,.095);dv=(cos(q)*L,R.uniform(-.095,.042),sin(q)*L)
    tip=add(base,dv);mid=mix(base,tip,.50);sd=(-sin(q)*w,-.013,cos(q)*w);n=unit((.28*cos(q),1,.28*sin(q)))
    green=(R.uniform(55,105),R.uniform(104,151),R.uniform(30,58));green=mul(green,.59+.36*(v+.35)+.11*cos(a+.5))
    midc=m.v(add(mid,(0,.02,0)),n,mul(green,1.05));vs=[m.v(pt,n,mul(green,f))for pt,f in [(base,.67),(sub(mid,sd),.88),(tip,1.18),(add(mid,sd),1.02)]]
    for h in range(4):m.ix.extend((vs[h],midc,vs[(h+1)%4]))
 return m
