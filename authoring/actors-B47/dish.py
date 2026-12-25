import math,numpy as np
def glazed(d,A):
 o=next(n for n in d['objects'] if n['id']=='hero-glazed-bowl')
 # One watertight lathed vessel plus a recessed, gently convex water meniscus; matte powder-blue
 # exterior, stippled unglazed footing and very restrained glint on the enamel lip.
 R=[(.001,.002,(30,78,134)),(.125,.002,(37,88,145)),(.166,.005,(27,83,154)),(.173,.011,(28,91,164)),(.174,.016,(41,111,187)),(.170,.026,(65,143,211)),(.151,.071,(78,157,226)),(.141,.085,(83,161,233)),(.135,.092,(109,180,238)),(.130,.093,(137,201,245)),(.125,.091,(138,207,247)),(.120,.086,(84,161,224)),(.114,.062,(50,131,202)),(.092,.032,(43,106,165)),(.001,.030,(54,124,179))]
 m=A.Mesh();N=30;idx=[]
 for i,(r,h,col) in enumerate(R):
  out=[];dr=R[min(len(R)-1,i+1)][0]-R[max(0,i-1)][0];dh=R[min(len(R)-1,i+1)][1]-R[max(0,i-1)][1]
  # Saturated royal-blue ceramic; a brighter top edge is actual rolled enamel.
  # Widen the low foot without faking a tilt or camera-facing image.
  rr=r*(1+.095*max(0.,1.-h/.081));rgb=np.array(col,dtype=float)
  rgb=np.clip(rgb*np.array([.54,.67,1.06])+[0.,0.,4.],0,255).astype(int)
  if 4<=i<=7:rgb=np.minimum([139,192,251],rgb+[6,21,8])
  if i in (8,9,10):rgb=np.array([(96,168,243),(161,215,251),(132,198,250)][i-8])
  if i>=11:rgb=np.minimum([146,211,252],rgb+[14,43,17])
  for j in range(N):
   q=2*math.pi*j/N;c,s=math.cos(q),math.sin(q);p=(rr*c,h,rr*s);normal=A.unit((dh*c,-dr,dh*s))
   out.append(m.pt(p,normal,rgb))
  if idx:
   for j in range(N):m.tri(idx[j-1],out[j-1],out[j]);m.tri(idx[j-1],out[j],idx[j])
  idx=out
 # The water is a separate clear dielectric shell rather than a light-blue painted disk.
 # A shallow volume covers the saturated blue ceramic interior; the four radial rings
 # create a genuine concave meniscus and changing viewing-angle glint.
 d['objects']=[x for x in d['objects']if x['id']!='hero-bowl-water'];d['meshes']=[v for v in d['meshes']if v['id']not in ('hero-bowl','hero-bowl-water')];sc=A.Scene(d);sc.mesh('hero-bowl',m);A.compact(d)
 # Resolve the watertight foot onto the physical mat, rather than sinking it into
 # the rush surface. Projected target is the floor position, not the brightest lip.
 mat=next(x for x in d['objects']if x.get('instance')=='geo-woven-mat')
 top=mat['position'][1]+.0106*mat['size'][1]*.5
 foot_alt=top-.002*1.029+.00015
 o.update(position=A.rd(A.plane(d,.2422,.9211,foot_alt)),size=A.rd([2*sc.scale['hero-bowl']*1.029]*3),surface_roughness=.49,finish='matte')
 water=A.Mesh();inds=[];rr=[(.0002,.062),(.058,.0621),(.096,.0624),(.108,.0645),(.1130,.0694)]
 for i,(r,h) in enumerate(rr):
  row=[]
  for j in range(24):
   t=2*math.pi*j/24;cs,sn=math.cos(t),math.sin(t);tilt=[0.,0.,-.013,-.12,-.48][i]
   row.append(water.pt((r*cs,h,r*sn),A.unit((tilt*cs,1,tilt*sn)),(166,214,248)))
  if inds:
   for j in range(24):water.tri(inds[-1][j-1],row[j],row[j-1]);water.tri(inds[-1][j-1],inds[-1][j],row[j])
  inds.append(row)
 sc.mesh('hero-bowl-water',water);A.compact(d);w=sc.place('hero-bowl-water','hero-bowl-water',o['position'],1.029,A.ID);w.update(finish='glass',material='aqua',surface_roughness=.16,tint_srgb=[231,245,255])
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
