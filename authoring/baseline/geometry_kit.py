"""Authored generative mesh library. Normals/colors built in physical world space."""
import math,struct,random
from math import sin,cos,pi,sqrt
def add(a,b):return tuple(x+y for x,y in zip(a,b))
def sub(a,b):return tuple(x-y for x,y in zip(a,b))
def mul(a,s):return tuple(x*s for x in a)
def dot(a,b):return sum(x*y for x,y in zip(a,b))
def cross(a,b):return(a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0])
def unit(a):
 q=sqrt(dot(a,a));return mul(a,1/q) if q>1e-10 else (0,1,0)
def mix(a,b,t):return add(mul(a,1-t),mul(b,t))
def rounded(a):return [round(v,6)for v in a]
def yaw(a):return [0,round(sin(a/2),8),0,round(cos(a/2),8)]
def rgb(c):return tuple(round(min(255,max(0,v))) for v in c)
def pack_norm_mesh(name,pos,nor,colors,ix):
 v=bytearray()
 for p,n,c in zip(pos,nor,colors):v.extend(struct.pack('<3h3b3B',*(max(-32767,min(32767,round(x*32767)))for x in p),*(max(-127,min(127,round(x*127)))for x in unit(n)),*rgb(c)))
 pp=[tuple(x/32767 for x in struct.unpack_from('<3h',v,j))for j in range(0,len(v),12)];ids=[]
 for j in range(0,len(ix),3):
  a,b,c=ix[j:j+3];w=cross(sub(pp[b],pp[a]),sub(pp[c],pp[a]))
  if dot(w,w)>1.2e-12:
   # The renderer flips the supplied shading normal on back faces. Normalize actual facet winding to the authored front.
   nsum=add(add(nor[a],nor[b]),nor[c]);ids.extend([a,c,b] if dot(w,nsum)<0 else [a,b,c])
 assert len(pp)<=8192 and len(ids)<=24576,(name,len(pp),len(ids));return dict(id=name,v12=v.hex(),i16=struct.pack('<%dH'%len(ids),*ids).hex())
class Mesh:
 def __init__(self):self.p=[];self.n=[];self.c=[];self.ix=[]
 def v(self,p,n,c):self.p.append(p);self.n.append(unit(n));self.c.append(rgb(c));return len(self.p)-1
 def face(self,*ps,c,n=None):
  n=n or cross(sub(ps[1],ps[0]),sub(ps[2],ps[0]));ix=[self.v(p,n,c)for p in ps]
  for j in range(1,len(ix)-1):self.ix.extend((ix[0],ix[j],ix[j+1]))
 def quad(self,a,b,c,d):self.ix.extend((a,b,c,c,d,a))
 def box(self,p,s,c):
  a=[[p[k]+(.5 if i&(1<<k)else -.5)*s[k]for k in range(3)]for i in range(8)]
  for ix in [(0,2,3,1),(4,5,7,6),(0,4,6,2),(1,3,7,5),(2,6,7,3),(0,1,5,4)]:self.face(*(a[i]for i in ix),c=c)
 def rod(self,a,b,ra,rb,c,segs=6):
  axis=unit(sub(b,a));r=unit(cross(axis,(0,1,0) if abs(axis[1])<.9 else(1,0,0)));t=cross(axis,r);w=[add(mul(r,cos(2*pi*j/segs)),mul(t,sin(2*pi*j/segs))) for j in range(segs)]
  z=[[self.v(add(p,mul(n,rad)),n,c)for n in w]for p,rad in [(a,ra),(b,rb)]]
  for j in range(segs):k=(j+1)%segs;self.quad(z[0][j],z[0][k],z[1][k],z[1][j])
 def surface(self,fn,nu,nv,wrap=False):
  rows=[]
  for j in range(nv+1):
   row=[]
   for i in range(nu+(not wrap)):
    u,v=i/nu,j/nv;e=.0005;p,c=fn(u,v);du=sub(fn(u+e if wrap else min(1,u+e),v)[0],fn(u-e if wrap else max(0,u-e),v)[0]);dv=sub(fn(u,min(1,v+e))[0],fn(u,max(0,v-e))[0]);row.append(self.v(p,cross(dv,du),c))
   rows.append(row)
  for j in range(nv):
   for i in range(nu):
    k=(i+1)%len(rows[j]);self.quad(rows[j][i],rows[j+1][i],rows[j+1][k],rows[j][k])
 def asset(self,name):
  lo=[min(x[k]for x in self.p)for k in range(3)];hi=[max(x[k]for x in self.p)for k in range(3)];cc=mix(lo,hi,.5);r=max(.0001,.5*max(sub(hi,lo)));return pack_norm_mesh(name,[mul(sub(x,cc),1/r)for x in self.p],self.n,self.c,self.ix),cc,r
class Builder:
 def __init__(self,d):self.d=d;d['version']=3;d.setdefault('meshes',[]);self.known={};self.n=0
 def mesh(self,name,m,mat='pearl',finish='matte'):
  d,c,r=m.asset(name);self.d['meshes'].append(d);t='geo-'+name;self.d['templates'].append(dict(id=t,mesh='custom:'+name,material=mat,finish=finish));self.known[name]=(c,r,t)
 def obj(self,t,p,s,a,id=None):
  self.n+=1;self.d['objects'].append(dict(id=id or 'geo-obj-'+str(self.n),instance=t,position=rounded(p),size=rounded(s),rotation=yaw(a)))
 def put(self,name,p=(0,0,0),s=(1,1,1),a=0,id=None):
  c,r,t=self.known[name];x,y,z=[v*k for v,k in zip(c,s)];self.obj(t,add(p,(x*cos(a)+z*sin(a),y,-x*sin(a)+z*cos(a))),mul(s,2*r),a,id)
 def prim(self,mesh,mat,p,s,fin='matte',a=0,id=None):
  t='geo-'+mesh+'-'+mat+'-'+fin
  if not any(k['id']==t for k in self.d['templates']):self.d['templates'].append(dict(id=t,mesh=mesh,material=mat,finish=fin))
  self.obj(t,p,s,a,id)
 def cut(self,*ks):self.d['objects']=[o for o in self.d['objects'] if not o['id'].startswith(ks)]
 def ray(self,u,v):
  c=self.d['camera'];e=c['eye'];f=unit(sub(c['target'],e));s=unit(cross(f,(0,1,0)));up=cross(s,f);k=math.tan(math.radians(c['fov'])*.5);return e,add(add(f,mul(s,(2*u-1)*k)),mul(up,(1-2*v)*k))
 def floor(self,u,v,y):
  e,ray=self.ray(u,v);return add(e,mul(ray,(y-e[1])/ray[1]))
 def sight(self,u,v,dist):
  e,ray=self.ray(u,v);return add(e,mul(ray,dist))
def band(m,path,section,color,closed=False):
 rows=[]
 for i,p in enumerate(path):
  dr=unit(sub(path[(i+1)%len(path) if closed else min(i+1,len(path)-1)],path[(i-1)%len(path) if closed else max(0,i-1)]));side=unit((dr[2],0,-dr[0]));row=[]
  for j,(w,h)in enumerate(section):
   prev=section[j-1];nx=section[(j+1)%len(section)];dh=nx[1]-prev[1];dw=nx[0]-prev[0];row.append(m.v(add(add(p,mul(side,w)),(0,h,0)),add(mul(side,-dh),(0,dw,0)),color))
  rows.append(row)
 for i in range(len(rows)if closed else len(rows)-1):
  k=(i+1)%len(rows)
  for j in range(len(section)):l=(j+1)%len(section);m.quad(rows[i][j],rows[k][j],rows[k][l],rows[i][l])
def smooth_span(b,name,uv,width,y=.19,rise=.21):
 path=[]
 for j in range(35):
  t=j/34;s=1-t;p=b.floor(*add(add(mul(uv[0],s*s),mul(uv[1],2*s*t)),mul(uv[2],t*t)),y);path.append((p[0],y+4*s*t*rise,p[2]))
 m=Mesh();sec=[(-.5,-.075),(-.53,-.02),(-.52,.035),(-.47,.083),(-.38,.10),(.38,.10),(.47,.083),(.52,.035),(.53,-.02),(.5,-.075)];band(m,path,[(w*width,h)for w,h in sec],(240,233,236));b.mesh(name,m);b.put(name)
def tuft(seed):
 rr=random.Random(seed);m=Mesh();cs=[(45,96,26),(62,119,29),(101,148,39),(59,112,42),(81,143,49)]
 for j in range(19):
  a=j*2.40+rr.uniform(-.3,.3);R=rr.uniform(.16,.72);p=(R*cos(a),rr.uniform(-.43,.62),R*sin(a));r=rr.uniform(.24,.50);ry=r*rr.uniform(.63,.91);ph=rr.random()*6;c=rr.choice(cs)
  def fn(u,v):
   a=2*pi*u;b=-1.54+3.08*v;rad=r*(1+.14*sin(3*a+ph)*cos(2*b)+.08*cos(5*a-2*b));return add(p,(rad*cos(a)*cos(b),ry*sin(b),rad*sin(a)*cos(b))),mul(c,.53+.46*v+.12*sin(4*a+ph))
  m.surface(fn,8,4,True);m.rod((0,-.70,0),p,.025,.008,(84,86,50),4)
  for k in range(19):
   a=rr.uniform(0,2*pi);b=rr.uniform(-1.12,1.4);pt=add(p,(r*cos(a)*cos(b),ry*sin(b),r*sin(a)*cos(b)));w=rr.uniform(.035,.1);sp=(-sin(a)*w,0,cos(a)*w);tip=(.13*cos(a),rr.uniform(-.02,.10),.13*sin(a));m.face(sub(pt,sp),add(pt,tip),add(pt,sp),c=mul(rr.choice(cs),.77+.2*sin(b)),n=(cos(a)*.4,.8,sin(a)*.4))
 return m
def flora(seed,dense=True):
 rr=random.Random(seed);m=Mesh()
 for i in range(170):
  x,z=rr.uniform(-1,1),rr.uniform(-1,1);h=rr.uniform(.04,.24);a=rr.uniform(0,pi*2);w=rr.uniform(.009,.027);p=(x,0,z);s=(-sin(a)*w,0,cos(a)*w);tip=(x+.06*cos(a),h,z+.06*sin(a));m.face(sub(p,s),tip,add(p,s),c=rr.choice([(74,123,28),(48,114,27),(117,150,32),(85,140,34)]),n=(.21,1,.16))
  if dense and i%4==0:
   c=rr.choice([(255,247,227),(249,241,216),(243,161,188),(246,205,95),(219,162,208),(239,226,246)]);k=rr.randint(6,9);ctr=m.v(tip,(0,1,0),(249,185,52));ids=[];r=rr.uniform(.04,.08)
   for j in range(2*k):
    a=pi*j/k;rad=r*(1 if j%2 else .48);ids.append(m.v(add(tip,(rad*cos(a),rr.uniform(.008,.022),rad*sin(a))),(0,1,0),c))
   for j in range(len(ids)):m.ix.extend((ctr,ids[(j+1)%len(ids)],ids[j]))
 return m
def tower(style=0):
 m=Mesh();fl=10+style*2
 for j in range(fl):
  y=j/fl;top=(j+1)/fl;r=.45*(1-.08*y)
  for lo,hi,r1,r2,c,d in [(y,y+.011,r*1.07,r*1.08,(226,237,239),(246,249,247)),(y+.011,y+.025,r*1.08,r*.98,(198,210,213),(145,170,187)),(y+.025,top-.011,r*.98,r*.98,(87,116,139),(135,160,176)),(top-.011,top,r*.98,r*1.065,(156,176,185),(218,232,232))]:
   def fn(u,v):
    a=pi*2*u;R=r1+(r2-r1)*v;return(R*cos(a),lo+(hi-lo)*v,R*sin(a)),mul(mix(c,d,v),.85+.15*cos(4*a+j*.05)**2)
   m.surface(fn,20,1,True)
 for k in range(14):
  a=k*2*pi/14;m.rod((.446*cos(a),0,.446*sin(a)),(.41*cos(a),.97,.41*sin(a)),.004,.003,(179,202,210),4)
 def cap(u,v):
  a=2*pi*u;th=1.55*v;return(.421*cos(a)*cos(th),1+.068*sin(th),.421*sin(a)*cos(th)),(228,239,245)
 m.surface(cap,20,4,True);return m
def pagoda():
 m=Mesh()
 for k in range(3):
  s=1-k*.22;y=.15+k*.3;m.box((0,y,0),(.54*s,.30,.55*s),(236,222,195))
  for j in range(4):
   a=j*pi/2
   def fn(u,v):
    x=(2*u-1)*(.46-.26*v)*s;z=(.46-.26*v)*s;return(x*cos(a)+z*sin(a),y+.095+.17*v*v+.044*(2*u-1)**2*(1-v),z*cos(a)-x*sin(a)),mix((157,45,32),(194,66,49),v)
   m.surface(fn,6,3)
 return m
