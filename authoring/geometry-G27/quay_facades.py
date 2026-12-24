"""Urban architecture pass: recessed curved bays, shallow teal cupola, stepped white rectangular flats, coast beyond the inlet."""
from geom49 import *
def normalized_asset(b,name,M):
 # Input local models in +/-0.5 XZ and 0..1 Y, the exact same metric authoring conventions as the original typed properties.
 asset=pack_norm_mesh(name,[(2*x,2*y-1,2*z)for x,y,z in M.p],M.n,M.c,M.ix);b.d['meshes'].append(asset)
 tid='geo-'+name;b.d['templates'].append(dict(id=tid,mesh='custom:'+name,material='pearl',finish='matte',tint_srgb=[253,251,248],surface_roughness=.42));return tid
def rect():
 m=Mesh();pearl=(244,242,235);bright=(253,249,243);sill=(207,210,217);blue=(139,164,192)
 # Recessed, broad pale-blue elevation: glazing really is behind the slab return, two uninterrupted
 # off-center limestone wings and slender side mullions form human-scale envelopes. No texture quad.
 m.box((0,.059,0),(.90,.118,.70),pearl);m.box((-.10,.462,-.04),(.58,.733,.64),blue)
 m.box((-.337,.476,-.004),(.18,.77,.76),pearl);m.box((.205,.531,-.056),(.23,.86,.74),bright)
 for k in range(1,6):
  y=.11+.126*k;m.box((-.11,y,.001),(.69,.019,.74),sill if k%2 else pearl)
 for x in [-.135,-.034]:m.box((x,.482,.29),(.014,.715,.042),(197,216,226))
 m.box((-.017,.866,-.005),(.7,.066,.74),bright);m.box((.123,.940,-.034),(.38,.086,.49),pearl);m.box((.08,.985,-.015),(.31,.027,.37),sill)
 return m
def rotunda():
 m=Mesh();levels=[(0,.449),(.03,.46),(.075,.442),(.225,.445),(.39,.443),(.565,.44),(.704,.44),(.730,.466),(.767,.461),(.83,.442),(.89,.385),(.94,.307),(.98,.172),(.997,.03)];N=22
 def pt(j,i,scale=1):
  h,r=levels[i];ang=2*pi*j/N;return(r*scale*cos(ang),h,r*scale*sin(ang))
 rows=[]
 for k,(h,r)in enumerate(levels):
  lo=levels[max(0,k-1)];hi=levels[min(k+1,len(levels)-1)];row=[]
  for j in range(N):
   a=2*pi*j/N;n=unit((cos(a)*(hi[0]-lo[0]),lo[1]-hi[1],sin(a)*(hi[0]-lo[0])));row.append(m.v(pt(j,k),n,(248,246,238)if k>6 else(238,239,239)))
  rows.append(row)
 for k in range(len(levels)-1):
  for j in range(N):
   j1=(j+1)%N
   if 2<=k<=5 and j in (3,4,6,12,13,14):
    # Continuous recessed bays with full masonry returns, visible blue-green recessed glass and low
    # horizontal floor plates; the end jambs cast actual shadows onto the inset glass.
    p0,p1,p2,p3=pt(j,k,.80),pt(j+1,k,.80),pt(j+1,k+1,.80),pt(j,k+1,.80)
    m.face(p0,p1,p2,p3,c=(140+3*(k%3),166+3*(j%3),189+2*(k%3)))
    m.face(pt(j,k),pt(j+1,k),p1,p0,c=(211,214,217));m.face(pt(j,k+1),pt(j+1,k+1),p2,p3,c=(182,195,207))
    if j in (3,6,12):m.face(pt(j,k),p0,p3,pt(j,k+1),c=(187,200,210))
    if j in (4,6,14):m.face(pt(j+1,k),p1,p2,pt(j+1,k+1),c=(226,230,230))
   else:m.quad(rows[k][j],rows[k+1][j],rows[k+1][j1],rows[k][j1])
 return m
def do(b):
 d=b.d;A=normalized_asset(b,'ivory-lagoon-hotel',rect());B=normalized_asset(b,'harbor-glazed-rotunda',rotunda())
 # Shallow cap only: this is the landmark that previously looked like a full half-egg atop a grain silo.
 old=next(m for m in d['meshes']if m['id']=='shore-residence-1');V=bytearray.fromhex(old['v12'])
 for k in range(0,len(V),12):
  qx,qy,qz,nx,ny,nz,r,g,bl=struct.unpack_from('<3h3b3B',V,k);h=.5+qy/65534
  if h<.68:y=h*.840/.68;ys=.840/.68
  else:y=.840+(h-.68)*.160/.32;ys=.160/.32
  struct.pack_into('<h',V,k+2,round(clamp((y-.5)*65534,-32767,32767)));n=unit((nx,ny/ys,nz));struct.pack_into('<3b',V,k+6,*(round(w*127)for w in n))
  if g>r+15:struct.pack_into('<3B',V,k+9,*rgb((r*.59,g*.78,bl*.82)))
 old['v12']=V.hex()
 rects={'pearl-quarter-03','pearl-quarter-04','geo-obj-14204','geo-obj-14206','geo-obj-14208','pearl-quarter-10','geo-obj-14210'}
 roundids={'pearl-quarter-00','geo-obj-14201','geo-obj-14209','geo-obj-14211','pearl-quarter-12'}
 for o in d['objects']:
  name=o['id'];u,v,D=projected(b,o['position']);t=o.get('instance','')
  if name in rects or (t.startswith('geo-seafront-block') and (int(name.split('-')[-1])%7==2)):o['instance']=A;o['rotation']=yaw(.94 if u<.5 else -.55)
  if name in roundids:o['instance']=B;o['rotation']=yaw(.46 if u<.5 else -.46)
 # Narrow the rear planted spit beyond the inhabited near city, by anchoring part of its footprint
 # farther west. This opens water gaps around the actual towers / blocks rather than painting an aqua card.
 def shift(x,z):
  return -42*clamp((-z-77.)/53.)**1.3*clamp((x+120)/63)
 for n in ('strait-landmass-0','distance-hills-1'):
  m=next(m for m in d['meshes']if m['id']==n);o=next(o for o in d['objects']if o.get('instance')=='geo-'+n)
  if n=='distance-hills-1':o['position'][0]-=37.;o['position'][1]*=.63;o['size'][1]*=.63;continue
  raw=bytearray.fromhex(m['v12']);P=o['position'];S=o['size']
  for j in range(0,len(raw),12):
   x,y,z=struct.unpack_from('<3h',raw,j);wx=P[0]+S[0]*x/65534;wz=P[2]+S[2]*z/65534
   dx=shift(wx,wz)
   if dx:struct.pack_into('<h',raw,j,round(clamp(x+dx*65534/S[0],-32767,32767)))
  m['v12']=raw.hex()
 for o in d['objects']:
  t=o.get('instance','');x,y,z=o['position']
  if x<9 and z< -77 and (t.startswith('geo-shore-')or t in (A,B)or t.startswith(('geo-seafront-block','geo-waterfront-villa','geo-strait-pagoda'))):
   o['position'][0]+=shift(x,z)
def apply(src,out):
 d=json.load(open(src));do(Builder(d));Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
