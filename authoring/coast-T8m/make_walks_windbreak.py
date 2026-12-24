"""Build opt-in nav collision from the actual ceiling-free walk surfaces of the five Dayline shots. Python standard library."""
from pathlib import Path
import argparse,json,math,struct,hashlib,collections,itertools
def sub(a,b):return tuple(i-j for i,j in zip(a,b))
def cross(a,b):return (a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0])
def xform(o,p):
 s=o['size'];q=o.get('rotation',[0,0,0,1]);v=tuple(p[i]*.5*s[i] for i in range(3));uv=cross(q,v);uuv=cross(q,uv)
 return tuple(o['position'][i]+v[i]+2*(uv[i]*q[3]+uuv[i]) for i in range(3))
def loadmesh(m):
 if 'v12' in m:return [tuple(k/32767 for k in a[:3])for a in struct.iter_unpack('<3h3b3B',bytes.fromhex(m['v12']))],list(x[0]for x in struct.iter_unpack('<H',bytes.fromhex(m['i16'])))
 return m['positions'],m['indices']
def fmt(a):return ' '.join(f'{i:.7f}'for i in a)
class Collision:
 def __init__(self):self.tris=[];self.walls=[];self.grid=collections.defaultdict(list)
 def tri(self,a,b,c):
  n=cross(sub(b,a),sub(c,a));det=-n[1]
  if n[1]<2e-5 or math.hypot(n[0],n[2])>n[1]*.89:return
  self.tris.append((a,b,c))
  for x in range(math.floor(min(p[0]for p in (a,b,c))/2),math.floor(max(p[0]for p in (a,b,c))/2)+1):
   for z in range(math.floor(min(p[2]for p in (a,b,c))/2),math.floor(max(p[2]for p in (a,b,c))/2)+1):self.grid[x,z].append((a,b,c,det))
 def wall(self,ps,pad=.0):
  self.walls.append((min(p[0]for p in ps)-pad,min(p[2]for p in ps)-pad,max(p[0]for p in ps)+pad,max(p[2]for p in ps)+pad))
 def heights(self,x,z):
  for a,b,c,dt in self.grid[math.floor(x/2),math.floor(z/2)]:
   u=((b[2]-c[2])*(x-c[0])+(c[0]-b[0])*(z-c[2]))/dt;v=((c[2]-a[2])*(x-c[0])+(a[0]-c[0])*(z-c[2]))/dt;w=1-u-v
   if min(u,v,w)>=-.00002:yield u*a[1]+v*b[1]+w*c[1]
 def stand(self,x,z,h):
  for a,b,c,d in self.walls:
   if (x-min(max(x,a),c))**2+(z-min(max(z,b),d))**2<=.2**2:return None
  hs=[v for v in self.heights(x,z)if h is None or h-.308<=v<=h+.218]
  if not hs:return None
  y=max(hs)
  for j in range(8):
   t=math.pi*j*.25
   if not any(y-.305<=v<=y+.215 for v in self.heights(x+.201*math.cos(t),z+.201*math.sin(t))):return None
  return y
def create(path,cat,out,k):
 raw=path.read_bytes();d=json.loads(raw);c=Collision();templates={a['id']:a for a in d['templates']};meshes={m['id']:m for m in d['meshes']};allow=[(),('geo-bullnose-bridge',),('geo-polished-porcelain',),('geo-planted-roof','geo-garden-bridge'),('geo-headland-path',)][k-1];centres=[]
 for o in d['objects']:
  name,t=o['id'],o.get('instance');m=templates.get(t,{}).get('mesh','')
  if k==1 and (name.startswith('west-bank-')or name.startswith('walk-')):
   vs=[xform(o,(x,1,z)) for x,z in [(-1,-1),(-1,1),(1,1),(1,-1)]];c.tri(*vs[:3]);c.tri(vs[0],vs[2],vs[3]);centres.append(o['position']);continue
  # A material split can move the earth triangles out of the grass mesh while
  # retaining the exact same geometry. Both are true collision surfaces.
  if t in allow or (k==5 and m=='custom:earthen-walk-surface'):
   ps,ix=loadmesh(meshes[m.removeprefix('custom:')]);vs=[xform(o,p)for p in ps];centres.append(o['position'])
   for i in range(0,len(ix),3):c.tri(*(vs[h]for h in ix[i:i+3]))
  # Opt-in static collision; use conservative bounds only where they cover a physically solid footprint.
  blocker=(k==1 and (name=='fridge-shell' or name.startswith(('bamboo-pot','seat-','pillar-')))) or (k==3 and (name.startswith('bamboo-pot')or t=='geo-tube-pearl-matte')) or (k==4 and t in ('geo-streamline-pavilion','geo-resting-capsule')) or(k==5 and t in ('geo-cast-overlook-seat','geo-coastal-branches','trail-oak-tree'))
  if blocker:
   if m.startswith('custom:'):
    vs=[xform(o,p)for p in loadmesh(meshes[m[7:]])[0]]
    if t in ('geo-coastal-branches','trail-oak-tree'):
     h=min(p[1]for p in vs);vs=[p for p in vs if p[1]<h+.60]
   else:
    fac=.40 if name.startswith('pillar-')else 1
    vs=[xform(o,(a*fac,-.6,b*fac))for a,b in itertools.product((-1,1),repeat=2)]
   c.wall(vs,.04)
 if k==3:c.walls.extend([(-100,-64,-6.32,48),(-65,-65,55,-11.55)])
 # Grounding test chooses a named, walkable starting point near the authored camera. For atrium, start on its actual bridge.
 eye=d['camera']['eye'];target=d['camera']['target'];near=centres[0]if k==2 else eye
 spots=[(sum(p[0]for p in tri)/3,sum(p[2] for p in tri)/3)for tri in c.tris]
 spots.sort(key=lambda p:math.dist(p,(near[0],near[2])));sp=None;best=-1
 for x,z in spots[:min(180,len(spots))]:
  h=c.stand(x,z,None)
  if h is None:continue
  # Prefer the intended camera heading but require a route along the actual surface, never movement by teleport.
  want=math.atan2(target[0]-eye[0],eye[2]-target[2])
  for a in [want+j*math.pi/6 for j in (0,-1,1,-2,2,-3,3,-4,4,5,-5,6)]:
   hh=h;dist=0
   for n in range(1,27):
    dd=n*.16;yy=c.stand(x+math.sin(a)*dd,z-math.cos(a)*dd,hh)
    if yy is None:break
    dist=dd;hh=yy
   score=dist+.26*math.cos(a-want)-.18*math.dist((x,z),(near[0],near[2]))
   if score>best:best=score;sp=(x,h,z,math.degrees(a),-3)
  if sp and best>4.0:break
 assert sp is not None,(path,len(c.tris),len(c.walls))
 lines=['aero-walk 1','scene '+hashlib.sha256(raw).hexdigest(),'catalog '+hashlib.sha256(cat).hexdigest(),'spawn start '+fmt(sp)]
 lines+=['floor '+fmt(sum((list(p)for p in tri),[]))for tri in c.tris];lines+=['wall '+fmt(w)for w in c.walls];out.write_text('\n'.join(lines)+'\n');print('shot',k,len(c.tris),'triangles',len(c.walls),'solids','spawn',fmt(sp),flush=True)
def main():
 p=argparse.ArgumentParser();p.add_argument('--scenes',type=Path,required=True);p.add_argument('--catalog',type=Path,required=True);p.add_argument('--out',type=Path,required=True);a=p.parse_args();a.out.mkdir(parents=True,exist_ok=True)
 for k in range(1,6):
  files=sorted(a.scenes.glob(f'{k:02}*.json'));assert len(files)==1,(k,files);create(files[0],a.catalog.read_bytes(),a.out/f'{k:02}.walk',k)
if __name__=='__main__':main()
