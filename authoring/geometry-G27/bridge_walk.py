"""Bake S2 physical foot surfaces from final engine JSON, including the approach lawn and ceramic threshold. This is not a hidden bridge across water."""
from geom49 import *
import pathlib,heapq,functools,importlib.util,hashlib
def main(doc,navlib,cat,out,replay,qa):
 spec=importlib.util.spec_from_file_location('walk',navlib);N=importlib.util.module_from_spec(spec);spec.loader.exec_module(N)
 d=json.loads(Path(doc).read_bytes());b=Builder(d);c=N.Collision();tm={t['id']:t for t in d['templates']};ms={m['id']:m for m in d['meshes']};ob={o['id']:o for o in d['objects']};C=b.d['camera']
 # We use only physically drawn geometry. The round pod's rear is not a new walk area; only its
 # explicit exposed threshold is included, so the player cannot walk through its walls.
 for o in d['objects']:
  id=o['id'];asset=tm.get(o.get('instance',''),{}).get('mesh','');inst=o.get('instance')
  if id!='geo-obj-134' and inst!='geo-bullnose-bridge':continue
  m=ms[asset.removeprefix('custom:')];ps,ix=N.loadmesh(m);vs=[N.xform(o,p)for p in ps]
  for j in range(0,len(ix),3):c.tri(*(vs[h]for h in ix[j:j+3]))
 # Front terrace of the elliptical base (flat sand/tube top, exact elevation), kept inside the
 # rendered mesh's radial outer boundary and in front of rather than through the shoji door.
 drum=ob['geo-obj-117'];cx,cy,cz=drum['position'];rx,sz=drum['size'][0]*.486,drum['size'][2]*.486;surface=cy+drum['size'][1]*.5
 rows=[]
 for j in range(25):
  a=-.160+(1.465+.160)*j/24
  rows.append([(cx+rx*r*sin(a),surface,cz+sz*r*cos(a))for r in (.715,.83,.925,.99)])
 def up(a,b,c0):
  if N.cross(N.sub(b,a),N.sub(c0,a))[1]<0:b,c0=c0,b
  c.tri(a,b,c0)
 for l,r in zip(rows,rows[1:]):
  for i in range(3):up(l[i],r[i],r[i+1]);up(l[i],r[i+1],l[i+1])
 # Standing height follows the actual top triangles. A bridge entry is not accepted merely because a
 # center point touches: x/z corners must all support the player's 20cm footprint and step limit.
 def H(x,z):
  hs=list(c.heights(x,z))
  if not hs:return None
  return c.stand(x,z,max(hs))
 def findpt(uv,geomOnly=None):
  x,_,z=b.floor(*uv,.38 if uv[1]>.7 else .61);spots=[]
  for n in range(-10,11):
   for m in range(-10,11):
    xx=x+n*.062;zz=z+m*.062;yy=H(xx,zz)
    if yy is not None:spots.append((n*n+m*m,xx,yy,zz))
  if not spots:raise ValueError(('no support',uv))
  h,xx,yy,zz=min(spots);return xx,yy,zz
 start=findpt((.957,.937));end=findpt((.397,.567));step=.102;bx,bz=start[0],start[2]
 @functools.lru_cache(None)
 def valid(i,j):
  if not(-12<bx+i*step<10 and -17<bz+j*step<4):return None
  return H(bx+i*step,bz+j*step)
 g=(round((end[0]-bx)/step),round((end[2]-bz)/step))
 if valid(*g) is None:
  f=sorted(((i*i+j*j,g[0]+i,g[1]+j)for i in range(-4,5)for j in range(-4,5)if valid(g[0]+i,g[1]+j)is not None))
  if not f:raise ValueError('unreachable rounded endpoint')
  g=tuple(f[0][1:])
 startcell=(0,0);prev={};cost={startcell:0};fr=[(math.dist(startcell,g),0,startcell)]
 while fr:
  _,cv,cc=heapq.heappop(fr)
  if cc==g:break
  if cv!=cost[cc]:continue
  sy=valid(*cc)
  for di,dj in [(1,0),(-1,0),(0,1),(0,-1),(1,1),(-1,1),(1,-1),(-1,-1)]:
   nx,ny=cc[0]+di,cc[1]+dj;hh=valid(nx,ny)
   if hh is None or (hh-sy)>.20 or (sy-hh)>.28:continue
   if di and dj and (valid(cc[0]+di,cc[1])is None or valid(cc[0],cc[1]+dj)is None):continue
   nc=cv+math.hypot(di,dj)+abs(hh-sy)*1.2
   if nc<cost.get((nx,ny),float('inf')):cost[nx,ny]=nc;prev[nx,ny]=cc;heapq.heappush(fr,(nc+math.dist((nx,ny),g),nc,(nx,ny)))
 if g not in prev:
  nearest=min(cost,key=lambda cell:math.dist(cell,g));xx=bx+nearest[0]*step;zz=bz+nearest[1]*step;yy=valid(*nearest);print('nearest actual available',xx,yy,zz,'uv',projected(b,(xx,yy,zz)), 'to',g);raise ValueError(('no dry navigable connection',start,end,'reachable',len(cost)))
 rev=[g]
 while rev[-1]!=startcell:rev.append(prev[rev[-1]])
 points=[(bx+cell[0]*step,bz+cell[1]*step)for cell in reversed(rev)]
 def segment(s,e,guard):
  d=math.dist(s,e);Nn=max(2,int(d/.045));last=None
  for k in range(Nn+1):
   t=k/Nn;x=s[0]*(1-t)+e[0]*t;z=s[1]*(1-t)+e[1]*t;y=H(x,z)
   if y is None or (last is not None and not(-.28<y-last<.195)):return False
   if guard:
    dx,dz=(e[0]-s[0])/max(d,.001),(e[1]-s[1])/max(d,.001)
    for sign in [-1,1]:
     if H(x+dz*.04*sign,z-dx*.04*sign)is None:return False
   last=y
  return True
 route=[points[0]];j=0
 while j<len(points)-1:
  k=min(len(points)-1,j+43)
  while k>j+1 and not segment(points[j],points[k],True):k-=1
  route.append(points[k]);j=k
 xs,zs=start[0],start[2];yaw0=math.atan2(route[1][0]-xs,zs-route[1][1]);yawp=yaw0;ops=[]
 def rec(n,ax):
  if n:
   if ops and ops[-1][1]==ax:ops[-1]=(ops[-1][0]+n,ax)
   else:ops.append((n,ax))
 for xx,zz in route[1:]:
  aim=math.atan2(xx-xs,zs-zz);dd=(aim-yawp+pi)%(2*pi)-pi;nt=int(round(abs(dd)*60/1.65));sign=1 if dd>0 else -1;rec(nt,(0,0,sign,0));yawp+=nt*sign*1.65/60;nn=round(math.dist((xs,zs),(xx,zz))*60/2.65);rec(nn,(1,0,0,0))
  for k in range(nn):xs+=sin(yawp)*2.65/60;zs-=cos(yawp)*2.65/60
 raw=Path(doc).read_bytes();sp=(start[0],start[1],start[2],math.degrees(yaw0),-3)
 lines=['aero-walk 1','scene '+hashlib.sha256(raw).hexdigest(),'catalog '+hashlib.sha256(Path(cat).read_bytes()).hexdigest(),'spawn start '+N.fmt(sp)]
 lines+=['floor '+N.fmt(sum((list(p)for p in tri),[]))for tri in c.tris];Path(out).write_text('\n'.join(lines)+'\n')
 Path(replay).write_text('aero-explore-input 1\n'+'\n'.join(' '.join(map(str,(n,*ax)))for n,ax in ops)+'\n')
 meta=dict(start=start,goal=end,approx_goal=[xs,zs],route=route,dist=sum(math.dist(l,r)for l,r in zip(route,route[1:])),ticks=sum(n for n,_ in ops),floor_tris=len(c.tris),half_contact=.2)
 Path(qa).write_text(json.dumps(meta,indent=2));print({k:v for k,v in meta.items()if k!='route'})
if __name__=='__main__':main(*sys.argv[1:7])
