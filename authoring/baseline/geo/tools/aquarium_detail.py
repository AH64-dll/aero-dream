"""Curved, accessible ceramic gallery and modeled harbour; no bitmap scene plates."""
from geometry_kit import *
def package(b):
 b.d["environment"]["atmosphere"]["canal_bounds"][0]=-4.66
 # Lower tank-floor elevation leaves measured clearance for both dolphins. Keep all optical solids connected.
 for o in b.d['objects']:
  key=o['id']
  if key=='right-tank-azure-floor':o['position'][1]=.2475;o['position'][0]=5.12;o['size'][0]=3.48
  elif key=='right-tank-blue-water-back':o['position'][0]=6.80
  elif key=='right-tank-smooth-ceiling':o['size'][0]+=1.26;o['position'][0]+=.63
  elif key=='right-tank-white-base':o['position'][1]=.125;o['size'][1]=.22
  elif key=='right-tank-cream-inlay':o['position'][1]=.235
  elif key=='right-tank-diaphanous-pane':o['position'][1]=2.5275;o['size'][1]=4.525
  elif key.startswith(('tank-flat-stone','tank-seat')):o['position'][1]-=.33
 # Replace initial kit elements, using complete structural sections instead of decorative outlines.
 b.cut('right-tank-smooth-ceiling','back-exterior-bottom-right')
 def keep(o):
  t=o['instance'];x,y,z=o['position'];s=o['size']
  if t in ['geo-portal-arches','geo-tank-shell-radius']:return False
  if t in ['geo-box-glass-glass','geo-tube-chrome-metal','geo-box-chrome-metal'] and z< -12.50:return False
  if t=='geo-bevel-ceramic-matte' and s[2]>14:return False
  if t=='geo-box-glass-glass' and s[2]>14:return False
  if t=='geo-bevel-ceramic-metal':return False
  if t=='geo-sphere-stone-matte':return False
  if t=='geo-sphere-ridge-grass':return False
  if t=='geo-box-teal-caustic':return False
  if len(s)>0 and s[1]<1.5 and -18.0<z< -17.0 and t.startswith('geo-bevel-'):return False
  return True
 b.d['objects']=[o for o in b.d['objects']if keep(o)]
 def plane(u,v,z):
  eye,ray=b.ray(u,v);return add(eye,mul(ray,(z-eye[2])/ray[2]))
 Z=-12.35;cen=(.298,.461)
 # Rounded rectangular inner reveal and moulded flares, true 3D depth and matte light gradients.
 rr=[]
 for ux,vy,degrees in [(1,1,0),(-1,1,90),(-1,-1,180),(1,-1,270)]:
  for j in range(11):
   a=math.radians(degrees+j*9);uu=ux*(.177-.052)+.052*cos(a);vv=vy*(.132-.067)+.067*sin(a);rr.append((uu,vv))
 arch=Mesh();lp=[]
 for su,sv,dz,col in [(1,1,-.55,(110,137,153)),(1,1,-.29,(153,172,191)),(1.015,1.025,-.12,(198,202,221)),(1.047,1.072,.075,(226,220,235)),(1.11,1.15,.25,(227,219,232)),(1.21,1.29,.29,(211,206,220)),(1.27,1.39,.12,(192,197,211)),(1.32,1.45,-.13,(175,188,202))]:
  ids=[]
  for i,(u,v) in enumerate(rr):
   p=plane(cen[0]+su*u,cen[1]+sv*v,Z+dz);normal=unit((-.46*u/.177,-.50*v/.132,1));ids.append(arch.v(p,normal,mul(col,.95+.05*sin(2.6*i/len(rr)))))
  if lp:
   for j in range(len(ids)):k=(j+1)%len(ids);arch.quad(lp[j],lp[k],ids[k],ids[j])
  lp=ids
 b.mesh('moulded-portal',arch);b.put('moulded-portal')
 x=cen[0];p=plane(x,cen[1],Z-.7);W=math.dist(plane(.121,cen[1],Z-.7),plane(.475,cen[1],Z-.7));H=math.dist(plane(x,.329,Z-.7),plane(x,.593,Z-.7))
 # Use the actual view through open glass; thin pane has support only at edge instead of multiple square storefront frames.
 glaze=Mesh();ps=[plane(cen[0]+u,cen[1]+v,Z-.72)for u,v in rr]
 ids=[glaze.v(q,(0,0,1),(215,237,250))for q in ps];cc=glaze.v(p,(0,0,1),(223,244,251))
 for j in range(len(ids)):glaze.ix.extend((cc,ids[j],ids[(j+1)%len(ids)]))
 b.mesh('porthole-glass',glaze,'glass','glass');b.put('porthole-glass');bar=Mesh()
 for v,lo,hi in [(.384,.13,.46),(.439,.121,.473),(.493,.121,.473)]:
  p1=plane(lo,v,Z-.33);p2=plane(hi,v,Z-.33);bar.rod(p1,p2,.025,.025,(100,124,139),6)
 p1=plane(.270,.329,Z-.33);p2=plane(.270,.591,Z-.33);bar.rod(p1,p2,.040,.044,(99,123,138),6)
 b.mesh('portal-sashes',bar);b.put('portal-sashes')
 # Interior cove as seamlessly radiused moulded shell from left base up into crown and across tank reveal.
 body=Mesh();strip=Mesh()
 xs=[(-4.5,.00),(-4.50,2.78),(-4.48,3.02),(-4.40,3.34),(-4.26,3.64),(-4.04,3.90),(-3.79,4.07),(-3.53,4.15),(-3.27,4.18),(-2.68,4.19),(-2,4.19),(-1.50,4.25),(-1.06,4.26),(-.71,4.28),(-.59,4.39),(-.54,4.53),(.60,4.53),(.68,4.40),(.78,4.33),(1.11,4.30),(2.16,4.28),(2.47,4.24),(2.80,4.14),(3.1,3.96),(3.34,3.70),(3.48,3.39),(3.50,3.19)]
 rows=[]
 for iz in range(11):
  z=-13.4+iz*1.75;row=[]
  for j,(x,y)in enumerate(xs):
   # Widen rear cove to avoid obscuring window edges; crown clears the top of the portal.
   if x < -1.9: x -= max(0,min(1,(-x-1.9)/2.35))*1.95
   if y>2.20:y+=.56*max(0,min(1,(y-2.2)/1.9))
   dx=xs[min(len(xs)-1,j+1)][0]-xs[max(0,j-1)][0];dy=xs[min(len(xs)-1,j+1)][1]-xs[max(0,j-1)][1];n=unit((dy,-dx,0));col=(212,219,233)if j not in [15,16] else(159,199,207)
   row.append(body.v((x,y,z),n,mul(col,.91+.08*cos(j*.59))))
  rows.append(row)
 for i in range(len(rows)-1):
  for j in range(len(xs)-1):body.quad(rows[i][j],rows[i][j+1],rows[i+1][j+1],rows[i+1][j])
 b.mesh('gallery-cove',body,'pearl','metal');b.put('gallery-cove')
 # Curved tank back return bows forward to delimit aquarium and arch similarly to a continuous molded wall.
 xx=plane(.543,.500,Z+.53)[0]
 for k in range(2):
  ys=[]
  for j in range(30):
   f=j/29;ys.append((xx+.54*sin(pi*f),.46+3.75*f,Z+.75+k*.07))
  for j in range(29):strip.rod(ys[j],ys[j+1],.25-.035*k,.25-.035*k,(203,213,223),10)
 b.mesh('tank-return',strip,'pearl','metal');b.put('tank-return')
 # Faint broad slab seams and actual chamfered dry-gallery boundary.
 floor=Mesh();grout=Mesh()
 for j in range(21):
  v=.592+j*(1.24-.592)/20;u=.26+.199*(v-.592)/.408
  if j:
   q0=prev;p0=b.floor(u,v,.083);q1=(p0[0]-5,.083,p0[2]);p1=(q0[0]-5,.083,q0[2]);col=(222,231,236) if (j//3)%2 else(225,233,238)
   floor.face(q0,p0,q1,p1,c=col,n=(0,1,0));floor.face(q0,add(q0,(.08,-.09,0)),add(p0,(.08,-.09,0)),p0,c=(176,200,203),n=(.85,.50,0))
   if j in [6,13]:grout.rod(p1,q0,.006,.006,(167,183,190),4)
  prev=b.floor(u,v,.083)
 b.mesh('polished-porcelain',floor,'pearl','matte');b.put('polished-porcelain')
 b.mesh('floor-grout',grout,'pearl','metal');b.put('floor-grout')
 # Uneven naturally pink quartz stepping pads. Shape and roughness distinct from white saucer.
 rock=Mesh()
 def rockfn(u,v):
  a=2*pi*u;th=-1.54+3.08*v;rd=cos(th)*(1+.071*cos(a*3)+.034*sin(5*a));h=.16*sin(th)
  var=.90+.08*sin(6*a+2*v)*cos(th)+.04*sin(13*a+v*27)+.11*sin(th)
  return (rd*cos(a),h,rd*.72*sin(a)),mul((229,182,203),var)
 rock.surface(rockfn,36,9,True);b.mesh('rose-quartz',rock)
 for j,(u,v,w)in enumerate([(.60,.835,.150),(.455,.744,.078),(.47,.707,.088),(.37,.650,.058),(.397,.624,.043)]):
  p=b.floor(u,v,.104);D=math.dist(b.d['camera']['eye'],p);r=w*D*.595;b.put('rose-quartz',p,(r,.40,r),a=j*.11)
 # Real harbor scene in opening. Scaling uses metric depth, no raster background.
 b.prim('box','aqua',(-2.3,-.15,-40),(56,.11,53),'caustic')
 for j in range(19):
  u=.07+j*.020;v=.492+.007*sin(j);p=b.sight(u,v,44+3.8*sin(j*1.7));b.prim('sphere','ridge',p,(1.9+.77*sin(j),1.25+.41*cos(j),1.65),'grass')
  if j%2==1:b.put('soft-aquarium-shrubs',add(p,(.38,.62,.19)),(1.43,1.22,1.38),j*1.5)
 def dock(a,c):
  vv=Mesh()
  for j in range(26):
   x=mix(a,c,j/25);q=mix(a,c,(j+.82)/25);side=mul(unit(cross(unit(sub(c,a)),(0,1,0))),.46);vv.face(add(x,side),sub(x,side),sub(q,side),add(q,side),c=(155,151,135),n=(0,1,0))
   if j%4==0:vv.rod(x,add(x,(0,-.63,0)),.07,.07,(106,123,125),7)
  return vv
 m=dock(b.floor(.302,.518,.18),b.floor(.46,.56,.18));b.mesh('harbor-pier',m);b.put('harbor-pier')
 for j,(u,v,D,W) in enumerate([(.302,.52,29,1.15),(.356,.53,22,1.01),(.414,.552,18,.97)]):
  p=b.floor(u,v,.074);b.prim('train-nose-refined','pearl',p,(W*1.3,W*.41,W*2.15),a=-.49);b.prim('bevel','navy',add(p,(0,W*.27,-.20)),(W*.87,W*.39,W*1.12),a=-.49);b.prim('bevel','pearl',add(p,(0,W*.49,-.20)),(W*.96,W*.094,W*1.26),a=-.49)
