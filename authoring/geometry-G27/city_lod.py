"""Static authoring LOD: keep nearby distinct landmarks, reduce old background buildings' continuous shell subdivisions.
No generic decimator, runtime LOD pop, texture filtering or changes to independent tree geometry."""
from geom49 import *
def do(b):
 for style in range(4):
  name='seafront-block'+str(style);m=Mesh();rx=[.86,.86,.9,.78][style];rz=[.72,.72,.76,.67][style];pw=[.58,.78,.46,.96][style]
  def level(u,v):
   a=2*pi*u;gx=math.copysign(abs(cos(a))**pw,cos(a));gz=math.copysign(abs(sin(a))**pw,sin(a));cap=clamp((v-[.65,.79,.69,.78][style])/[.35,.21,.31,.22][style]);rad=(1-.04*v)*(1-[.49,.37,.23,.65][style]*cap**1.1);return(rx*gx*rad,-1+2*v,rz*gz*rad),mul((249,246,237),.98+.018*cos(a*2+.5))
  m.surface(level,16,7,True);m.face(*(level(i/16,1)[0]for i in range(16)),c=(245,243,231),n=(0,1,0))
  nr=[5,4,3,6][style]
  for j in range(nr):
   a0=.09+j*.78/nr;a1=a0+.35/nr
   for side in range(4):
    for col in range([2,2,1,2][style]):
     u0=(side+.18+col*.31)/4;u1=u0+(.038 if style!=2 else .052);pts=[]
     for u,v in [(u0,a0),(u1,a0),(u1,a1),(u0,a1)]:
      (x,y,z),_=level(u,v);pts.append((x*1.008,y,z*1.008))
     m.face(*pts,c=[(167,192,202),(178,201,208),(168,192,202),(183,204,207)][(col+j+side)%4])
  for hh in [.66]:
   ring=[]
   for i in range(17):
    p,_=level(i/16,hh);ring.append((p[0]*1.017,p[1],p[2]*1.017))
   band(m,ring,[(-.004,-.019),(-.006,.017),(.013,.025),(.026,.014),(.021,-.014)],(238,239,231))
  if style in (0,3):m.rod((.04,.99,.01),(.045,1.09,.01),.065,.039,(240,242,234),9)
  item=next(x for x in b.d['meshes']if x['id']==name)
  # Reject unknown topology-bound user attachments rather than corrupting texture or bent-normal charts.
  if any(x in item for x in ('uv16','sky8','surface_map')):raise ValueError('secondary facade has unmapped channels')
  item.update(pack_norm_mesh(name,[(x,y/.99 if -.98<y<.98 else clamp(y,-1,1),z)for x,y,z in m.p],m.n,m.c,m.ix))
def apply(src,out):
 d=json.load(open(src));do(Builder(d));Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
