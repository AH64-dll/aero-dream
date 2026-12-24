"""Synthesize the actual continuous formed gallery ceiling. Attached pearl rails curve into the portal.
Preserves original low side wall and floor, intrinsic physical height, real lamps, editable materials and normals.
The tank, floor, and exhibits are deliberately untouched. Independent of camera or capture time.
"""
import math,sys,struct,copy
def apply(d,kit):
 sys.path.insert(0,str(kit));from geometry_kit import Builder,Mesh,unit,add,mul,sub,mix
 ns=['gallery-cove','ceiling-well','glazed-linear-light-troughs','lavender-linear-diffusers'];oid={o['instance']:o for o in d['objects']if o.get('instance')in {'geo-'+k for k in ns}};ms={m['id']:m for m in d['meshes']};m=ms['gallery-cove'];o=oid['geo-gallery-cove']
 v=bytes.fromhex(m['v12']);vs=[tuple(o['position'][k]+q*o['size'][k]/65534 for k,q in enumerate(struct.unpack_from('<3h',v,j)))for j in range(0,len(v),12)]
 # Old wall and floor below the outset of the ceiling's first collector, carried through exactly.
 xy=struct.iter_unpack('<3H',bytes.fromhex(m['i16']));ix=[tri for tri in xy if sum(vs[i][0] for i in tri)/3 < -5.27]
 m['i16']=b''.join(struct.pack('<3H',*tri)for tri in ix).hex()
 old=[k for k in ns if k!='gallery-cove'];tids={'geo-'+k for k in old};d['objects']=[o for o in d['objects']if o.get('instance')not in tids];d['templates']=[t for t in d['templates']if t['id']not in tids];d['meshes']=[m for m in d['meshes']if m['id']not in old]
 b=Builder(d);L=Mesh();R=Mesh();C=Mesh();rails=Mesh();opal=Mesh()
 def smooth(x):
  x=max(0,min(1,x));return x*x*(3.-2*x)
 def mix1(a,b,t):return a+(b-a)*t
 def axes(z):
  # True projecting sweep: when the profiles reach the portal's radiused frame they
  # straighten into its fascia and sink smoothly rather than making a floating black cap.
  t=smooth((-9.4-z)/3.15);l=-2.193+.18*z+.16*t;r=.401+.136*z+.095*t
  return(l,r,.395-.06*t,.50-.08*t)
 def deck(x,z):
  l,r,lw,rw=axes(z);far=smooth((-10.05-z)/2.73)
  # Cylindrical wall-to-cove weld, with tangent instead of triangle crease, and new
  # soft lip near optical boundary of the aquarium. No authored image-space value.
  h=5.22-.88*(1-smooth((x+5.27)/1.38))**1.55
  h-=.15*math.exp(-((x-2.42)/1.12)**2)
  h-=.202*far*(.56+.44*math.exp(-((x-(l+r)/2)/3.1)**2))
  for a,w in [(l,lw),(r,rw)]:
   rr=(x-a)/w
   h-=.34*math.exp(-1.58*rr*rr)
  return h
 def nrm(x,z):
  h=.008;return unit(((deck(x+h,z)-deck(x-h,z))/(2*h),-1.,(deck(x,z+h)-deck(x,z-h))/(2*h)))
 def draw(mesh,key,nc,col):
  p=[]
  for j in range(30):
   z=mix1(-12.70,6.8,j/29);l,r,wl,wr=axes(z);cuts=(-5.27,l-wl,l+wl,r-wr,r+wr,3.6301);x0,x1=cuts[key:key+2];row=[]
   for k in range(nc+1):
    t=k/nc;x=mix1(x0,x1,t);c=col(t,x,z)
    row.append(mesh.v((x,deck(x,z),z),nrm(x,z),c))
   if p:
    for k in range(nc):mesh.quad(p[k],p[k+1],row[k+1],row[k])
   p=row
 draw(L,0,15,lambda t,x,z:mix((111,146,152),(144,157,169),t))
 def nacre(t,x,z):
  # Brighter slightly lilac underside; no painted white bulbs or camera-tied strips.
  f=math.sin(t*math.pi)**1.3
  return mix((154,169,179),(212,188,226),f)
 draw(rails,1,19,nacre);draw(C,2,10,lambda t,x,z:mix((159,188,179),(177,196,189),math.sin(t*math.pi)))
 draw(rails,3,19,nacre);draw(R,4,15,lambda t,x,z:mix((183,181,176),(204,192,178),t))
 for j in (0,1):
  for k in range(31):
   z=-12.04+k*.598;cx=axes(z)[j];u=.068;vv=.102
   # Recessed lens at apex follows real continuous arc and depth. Cocoon with translucent pearl lip.
   cen=opal.v((cx,deck(cx,z)-.012,z),(0,-1,0),(253,239,250));ring=[]
   for m0 in range(12):
    th=math.tau*m0/12;x=cx+u*math.cos(th);zz=z+vv*math.sin(th)
    ring.append(opal.v((x,deck(x,zz)-.003,zz),nrm(x,zz),(238,200,234)))
   for k0 in range(12):opal.ix.extend([cen,ring[k0],ring[(k0+1)%12]])
 for name,mesh,fin,c,rg in [('gallery-cove-satin-soffit',L,'wet-porcelain',[220,225,227],.68),('gallery-cove-tank-baffle',R,'wet-porcelain',[238,235,224],.68),('ceiling-well',C,'silvered-glass',[149,202,197],.53),('glazed-linear-light-troughs',rails,'wet-porcelain',[228,218,242],.55),('lavender-linear-diffusers',opal,'glow',[253,217,245],.40)]:
  b.mesh(name,mesh,'pearl',fin);b.put(name,id='sculpture-'+name);d['templates'][-1].update(tint_srgb=c,surface_roughness=rg)
 # Remount beams on the physical pearl luminaires; other room and exhibit sources remain untouched.
 for sp in d['lights']['daylight']['strips']:
  if sp.get('facing')==[0.,-1.,0.]and 4.8<sp['a'][1]<4.84:
   j=int(sp['a'][0]>-1);z0=sp['a'][2];z1=sp['b'][2];x0=axes(z0)[j];x1=axes(z1)[j];sp['a']=[round(x0,4),round(deck(x0,z0)-.035,4),z0];sp['b']=[round(x1,4),round(deck(x1,z1)-.035,4),z1];sp['color']=[.98,.84,.96]
 return d
if __name__=='__main__':
 import json
 from pathlib import Path
 a,b,kit=sys.argv[1:4];Path(b).write_text(json.dumps(apply(json.load(open(a)),kit),separators=(',',':')))
