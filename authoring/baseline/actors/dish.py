import math
def glazed(d,A):
 o=next(n for n in d['objects'] if n['id']=='hero-glazed-bowl')
 # One watertight lathed vessel plus a recessed, gently convex water meniscus; matte powder-blue
 # exterior, stippled unglazed footing and very restrained glint on the enamel lip.
 R=[(.001,.002,(30,78,134)),(.125,.002,(37,88,145)),(.166,.005,(27,83,154)),(.173,.011,(28,91,164)),(.174,.016,(41,111,187)),(.170,.026,(65,143,211)),(.151,.071,(78,157,226)),(.141,.085,(83,161,233)),(.135,.092,(109,180,238)),(.130,.093,(137,201,245)),(.125,.091,(138,207,247)),(.120,.086,(84,161,224)),(.114,.062,(50,131,202)),(.092,.032,(43,106,165)),(.001,.030,(54,124,179))]
 m=A.Mesh();N=48;idx=[]
 for i,(r,h,col) in enumerate(R):
  out=[];dr=R[min(len(R)-1,i+1)][0]-R[max(0,i-1)][0];dh=R[min(len(R)-1,i+1)][1]-R[max(0,i-1)][1]
  for j in range(N):
   q=2*math.pi*j/N;c,s=math.cos(q),math.sin(q);p=(r*c,h,r*s);normal=A.unit((dh*c,-dr,dh*s))
   out.append(m.pt(p,normal,col))
  if idx:
   for j in range(N):m.tri(idx[j-1],out[j-1],out[j]);m.tri(idx[j-1],out[j],idx[j])
  idx=out
 # Subtle actual raised water at rim. It does not mirror the source image; it is world geometry.
 rgb=(55,132,191);cen=m.pt((0,.069,0),(0,1,0),rgb);ring=[]
 for j in range(N):
  q=j*2*math.pi/N;c,s=math.cos(q),math.sin(q);r=.1136;ring.append(m.pt((r*c,.073,r*s),A.unit((-.068*c,1,-.068*s)),(82,155,211)))
 for j in range(N):m.tri(cen,ring[j],ring[j-1])
 d['meshes']=[v for v in d['meshes']if v['id']!='hero-bowl'];sc=A.Scene(d);sc.mesh('hero-bowl',m);A.compact(d)
 o.update(position=A.rd(A.plane(d,.246,.897,.085)),size=A.rd([2*sc.scale['hero-bowl']*1.05]*3),surface_roughness=.67,finish='matte')
def cheek(d,A):
 # Articulated left/right labial lining runs from the upper gum to the lower jaw. This avoids
 # the hollow see-through polygon or three disconnected rigid wedges when the animal yawns.
 o=next(n for n in d['objects'] if n['id']=='hero-shiba-mandible')
 key='hero-mint-shiba-buccal';d['objects']=[n for n in d['objects']if not n['id'].startswith('hero-palate-')]
 d['meshes']=[m for m in d['meshes'] if m['id']!='hero-mint-shiba-int']
 X=[.006,.020,.034,.047,.060,.077,.093,.107,.118];Z=[.049,.054,.057,.057,.054,.047,.040,.033,.022]
 m=A.Mesh();w=[];R=7
 for sign in [-1,1]:
  grids=[]
  for i,(x,z) in enumerate(zip(X,Z)):
   u=i/(len(X)-1);rr=[]
   for j in range(R):
    f=j/(R-1);v=f*f*(3-2*f); yy=.018+.036*u + (-.017-.009*math.sin(math.pi*u))*f
    zz=z*(.79+.16*math.sin((.3+.65*f)*math.pi))-.005*math.sin(math.pi*f)
    # Position about bone origin (new space) and continuous inner-mouth lining. Film no input.
    col=A.mix((17,12,16),(46,24,31),.17+.45*f+.16*math.sin(math.pi*u)*math.sin(math.pi*f))
    rr.append(m.pt((x,yy,zz*sign),A.unit((.19*(u-.4),.12*(1-2*f),sign)),col));w.append(round(255*v))
   if grids:
    for j in range(1,R):m.tri(grids[-1][j-1],rr[j],rr[j-1]);m.tri(grids[-1][j-1],grids[-1][j],rr[j])
   grids.append(rr)
 m.bounds_radius=.26;sc=A.Scene(d);sc.mesh(key,m);A.compact(d)
 sc.place('hero-cheek-lining',key,o['position'],.95,A.ID,'hero-shiba-neck')['surface_roughness']=.80
 d['skin'].append(dict(mesh=key,pivot=[0,0,0],track=o['animation'],weights=bytes(w).hex()))
