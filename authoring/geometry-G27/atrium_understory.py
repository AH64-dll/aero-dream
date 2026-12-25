"""The living rear shoreline, a physically planted, irregular terrace, and a real sculptural niwaki.
No source images, projected textures, or image plane(s). Reuses the existing photo-meadow map."""
from geom49 import *
from copy import deepcopy
def do(b):
 d=b.d;ob={o['id']:o for o in d['objects']};r=random.Random(29413);b.n=1600
 def instance(name,p,sz,q=0):
  b.obj('geo-'+name,p,sz,q,'garden26-'+name+'-'+str(b.n))
 # The original sculpt at X5.7 Z-14.4 has a straight-limbed "umbrella" silhouette. Preserve
 # neighboring trees in the shared bark object but model this one with opening pads & swaying branches.
 m=next(m for m in d['meshes']if m['id']=='shaped-bonsai-trees');center=ob['geo-obj-483']['position'];scale=ob['geo-obj-483']['size'][0]
 verts=list(struct.iter_unpack('<3h3b3B',bytes.fromhex(m['v12'])));ps=[tuple(c+v[k]*scale/65534 for k,c in enumerate(center))for v in verts];ix=struct.unpack('<%dH'%(len(m['i16'])//4),bytes.fromhex(m['i16']));ids=[]
 for j in range(0,len(ix),3):
  t=ix[j:j+3];p=tuple(sum(ps[i][k]for i in t)/3 for k in range(3))
  if p[0]>3.5 and p[2]<-11.2:continue
  ids+=t
 remap={idx:i for i,idx in enumerate(sorted(set(ids)))};m['v12']=b''.join(struct.pack('<3h3b3B',*verts[ix])for ix in sorted(remap)).hex()
 m['i16']=struct.pack('<%dH'%len(ids),*(remap[ix]for ix in ids)).hex()
 d['objects']=[o for o in d['objects']if o['id']not in {'geo-obj-'+str(i)for i in range(286,339)}]
 def ringbranch(m,pts,rads,col,nn=8):
  rows=[]
  for j,(p,rad)in enumerate(zip(pts,rads)):
   axis=unit(sub(pts[min(j+1,len(pts)-1)],pts[max(0,j-1)]));side=unit(cross(axis,(0,0,1) if abs(axis[2])<.90 else(1,0,0)));front=unit(cross(axis,side));row=[]
   for k in range(nn):
    a=2*pi*k/nn;norm=unit(add(mul(side,cos(a)),mul(front,sin(a))));flute=.91+.14*(.5+.5*sin(3*a+j*.49));row.append(m.v(add(p,mul(norm,rad*flute)),norm,mul(col,.9+.14*sin(a+.8*j))))
   rows.append(row)
  for l,h in zip(rows,rows[1:]):
   for i in range(nn):m.quad(l[i],h[i],h[(i+1)%nn],l[(i+1)%nn])
 # Each radial fan consists of physical three-faced individual needle sprays, with integrated
 # branchlets carrying them. Group spacing and density are independent of camera direction.
 spr=Mesh();rng=random.Random(2847)
 for k in range(10):
  a=k*2.3999+.13*rng.random();l=.26+.67*rng.random();m0=(0,.012,0);v=(l*cos(a),.08+.18*rng.random(),l*.73*sin(a));spr.rod(m0,v,.008,.002,(92,101,60),4)
  for j in range(1,7):
   f=j/8;P=mix(m0,v,f);q=a+(-1 if j%2 else 1)*rng.uniform(.33,1.09);D=(cos(q),0,sin(q));S=(-D[2],0,D[0]);le=rng.uniform(.15,.36)*(1-.24*f);wd=rng.uniform(.025,.048);base=add(P,(0,.005,0));crest=add(add(base,mul(D,le*.52)),(0,le*.38,0));tip=add(add(base,mul(D,le)),(0,le*.33,0));z=add(crest,mul(S,-wd));h=add(crest,mul(S,wd));c=rng.choice([(37,91,39),(44,106,47),(57,113,46),(62,125,51),(77,131,61),(41,89,49),(49,111,62)])
   spr.face(base,z,tip,c=mul(c,.95),n=unit(add(mul(S,-.7),(0,1,0))));spr.face(base,tip,h,c=c,n=unit(add(mul(S,.7),(0,1,0))))
 b.mesh('niwaki-needle-spray',spr,'pearl','foliage');wood=Mesh()
 # Root flare and sweeping, heavy, asymmetrically bent mature Japanese pine.
 g=ob['geo-obj-285']['position'];base=(g[0],.12,g[2]);D=projected(b,base)[2];top=b.sight(.845,.348,D+.11)
 def P(u,v,dz=0):return b.sight(u,v,D+dz)
 trunk=[base,P(.811,.539),P(.824,.514),P(.864,.488),P(.863,.454),P(.835,.425),P(.842,.394),P(.867,.373),top];rads=[.36,.29,.25,.22,.182,.147,.106,.067,.014];ringbranch(wood,trunk,rads,(71,64,43),11)
 for j in range(8):
  a=j*2.4;p=add(base,(.60*cos(a),-.085,.42*sin(a)));ringbranch(wood,[add(base,(0,.18,0)),mix(base,p,.56),p],[.15,.084,.018],(81,72,45),5)
 for j,(u,v,w,dz,joint)in enumerate([(.704,.472,.052,-.45,2),(.766,.453,.078,-.44,3),(.867,.451,.072,.74,3),(.911,.434,.073,.06,4),(.805,.421,.067,-.30,4),(.735,.403,.052,-.27,5),(.851,.395,.055,.82,5),(.901,.378,.065,.22,6),(.833,.357,.069,-.20,7)]):
  tip=P(u,v,dz);root=trunk[joint];knee=mix(root,tip,.53);knee=add(knee,(.1,-.23,.04))
  ringbranch(wood,[root,mix(root,knee,.45),knee,mix(knee,tip,.62),tip],[rads[joint]*.64,rads[joint]*.50,.083,.051,.015],(78,72,48),6)
  wd=D*1.30*w
  for l in range(16):
   a=l*2.4+j*.43;rr=math.sqrt((l+.2)/16);off=(wd*rr*.93*cos(a),wd*(.05+.10*(1-rr**2))+.07*r.random(),wd*rr*.62*sin(a))
   p=add(tip,off);sc=wd*r.uniform(.37,.64)
   b.put('niwaki-needle-spray',p,(sc,sc*.86,sc*.85),a+r.uniform(-.68,.68),id='garden26-needles-'+str(b.n))
 # Broken rear shore is banked toward the gallery and bends around the ends of the water, not a
 # row of floating rocks. Every shrub rests on an actual grassy mound.
 for j,(u,v,w,zs,h)in enumerate([(-.025,.555,3.7,3.1,1.18),(.067,.546,3.0,2.7,.94),(.151,.518,3.75,2.5,1.14),(.447,.534,2.4,2.6,.86),(.524,.526,3.1,3.1,1.14),(.603,.526,3.6,2.9,1.23),(.677,.525,3.7,2.5,.96),(.747,.534,3.6,2.6,1.17),(.827,.527,3.3,3.2,1.30),(.902,.532,3.4,2.7,.97),(.983,.54,3.4,2.5,.82)]):
  root=b.floor(u,v,.08);q=r.uniform(-.48,.62);instance('mossy-islet',add(root,(0,.32,0)),(w*1.73,h*1.72,zs*1.7),q)
  for k in range(9):
   a=k*2.4+q;rr=.19+.74*math.sqrt((k+.5)/10);x=w*.47*rr*cos(a);z=zs*.46*rr*sin(a);y=.35+h*.71*math.sqrt(max(0,1-rr*rr));p=add(root,(x,y,z));sc=r.uniform(.81,1.47)*(1.15 if j in [4,6,8]else 1)
   instance('atr-leaves',p,(sc*1.45,sc*.80,sc*1.05),a)
   if k%3==0:instance('wetland-sedge',add(p,(.23,-.24,.2)),(.93,.85,.93),a+.9)
   if k%3==1:
    z1=add(root,(w*.73*cos(a),.16,zs*.63*sin(a)));sc=r.uniform(.23,.46);instance('waterworn-moss-stone',z1,(sc*1.59,sc*.72,sc*1.12),a)
  if j in [1,4,6,8]:
   # Dwarf shrubs at selected discontinuities, not the same repeated pair in every window.
   for s in range(6):
    p=add(root,(w*.34*cos(s*2.4),.84+h*.43+.32*sin(s*1.1),zs*.31*sin(s*2.4)))
    sz=r.uniform(.88,1.37);instance('atr-leaves',p,(sz*1.48,sz*1.14,sz*1.24),s*1.25+q)
 install(b,'trained-pine-boughs',wood)
def apply(src,out):
 d=json.load(open(src));do(Builder(d));Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
