"""Two original lofted bottlenose forms, fully editable. Read no video/pixels.
The peduncle and flukes now bend with their trunk via a weighted pivot; no floating mesh joints.
"""
import sys,json,numpy as np,math
from pathlib import Path
def update(d,A):
 def smooth(t):t=max(0.,min(1.,t));return t*t*(3-2*t)
 def interp(xs,ys,xx):
  # Monotone interpolating cubic. Zero slope at extrema avoids pinches in this anatomical section.
  slope=np.diff(ys)/np.diff(xs);der=np.zeros(len(xs));der[0]=slope[0];der[-1]=slope[-1]
  for i in range(1,len(xs)-1):
   if slope[i-1]*slope[i]>0: der[i]=2/(1/slope[i-1]+1/slope[i])
  j=min(len(xs)-2,max(0,np.searchsorted(xs,xx)-1));h=xs[j+1]-xs[j];s=(xx-xs[j])/h
  return (2*s**3-3*s*s+1)*ys[j]+(s**3-2*s*s+s)*h*der[j]+(-2*s**3+3*s*s)*ys[j+1]+(s**3-s*s)*h*der[j+1]
 def make(lower):
  # X = rostrum, Y = dorsal. Thin tail stock follows the smooth back contour, melon narrows
  # abruptly at the beak. Base and thin rear edges of true hydrofoils are three-dimensional.
  m=A.Mesh();xs=np.array([-.874,-.84,-.78,-.67,-.54,-.43,-.29,-.15,.0,.15,.27,.36,.411,.45,.49,.54,.60,.647,.665])
  Y=[-.065,-.064,-.055,-.026,.012,.041,.064,.080,.081,.065,.038,.012,.000,-.018,-.030,-.033,-.040,-.043,-.044]
  H=[.012,.027,.040,.049,.064,.089,.126,.158,.172,.170,.15,.115,.084,.046,.029,.027,.022,.014,.005]
  W=[.040,.063,.057,.052,.064,.088,.126,.152,.175,.181,.165,.129,.099,.066,.051,.048,.041,.023,.008]
  if not lower:
   # A short beak and fuller forehead distinguish an arched dolphin from a long pointed fish.
   xs[12:]=[.438,.479,.501,.531,.561,.597,.607];Y[9:]=[.070,.056,.034,.012,-.011,-.020,-.023,-.029,-.033,-.034];H[9:]=[.172,.158,.139,.108,.055,.033,.029,.024,.014,.005];W[9:]=[.181,.169,.147,.119,.073,.055,.051,.044,.025,.008]
  def C(p,t,c,s):
   # Underwater blue-grey flank, subtle pale lip. Avoid an unlit pure-white belly cut out
   # against blue water; dorsal is shaded by its actual smoothly blended anatomical normals.
   val=smooth((-.10-c)/1.32);top=(47,82,103) if not lower else (182,201,208)
   belly=(64,98,122) if not lower else (205,218,222)
   col=np.array(A.mix(top,belly,val),float)
   # soft countershaded flank running up toward tail, never drawn in camera coordinates
   b=math.exp(-((c+.21+.17*math.sin(2.9*p[0]))/.22)**2);col+=np.array([6,10,13])*b;col+=np.array([17,21,24])*smooth((c-.36)/.62)*(1.0 if not lower else 1.0)
   if not lower:
    # Natural bottlenose countershading: slate dorsal band and a light blue-gray
    # ventrolateral shoulder. The optical receiver remains physically aware of real tank depth.
    dorsal=smooth((c-.48)/.40);vent=smooth((-.11-c)/.70)
    col+=np.array([57,51,45])*vent+np.array([47,40,33])*dorsal
   # Gray-silver companion has a lighter narrow dorsal tract over darker shoulders and
   # pectoral surfaces, not a uniformly chalk-white body. Light is still evaluated by
   # the actual water receiver; changing illumination can extinguish the band's visibility.
   if lower:
    c0=np.array(A.mix((131,164,181),(107,147,163),val),float)
    rib=smooth((c+.26)/.62);cap=smooth((c-.30)/.43);slip=.88+.12*smooth((p[0]+.69)/.36)
    col=c0+slip*(np.array([55,47,37])*rib+np.array([58,37,28])*cap)
    # Narrow brighter lateral ridge over the shoulder sweeps into the fluke; contrast is local to this coat, not the entire tank.
    band=math.exp(-((c-(.45+.04*math.sin(4*p[0])))/.17)**2);shade=math.exp(-((c-(.055+.025*math.sin(4*p[0])))/.14)**2)
    col+=slip*(np.array([41,37,31])*band-np.array([28,23,19])*shade)
   return col
  rows=[]
  for x in np.linspace(xs[0],xs[-1],44):
   rows.append((x,interp(xs,Y,x),.012*math.sin((x+.9)*3.3),interp(xs,H,x),interp(xs,W,x)))
  m.tube(rows,C,36)
  # closed lens-shaped foil sewn (buried at root) into the body, with softly tapering curved edges.
  def foil(R,orientation,col):
   N=16;rows=[]
   for k,(x,y,z,chord,thick) in enumerate(R):
    row=[]
    for j in range(N):
     a=2*math.pi*j/N;c,s=math.cos(a),math.sin(a)
     off=chord*c;tt=thick*s*(1+.31*c)
     p=(x+off,y+(tt if orientation=='h'else 0),z+(tt if orientation=='v'else 0));row.append(p)
    rows.append(row)
   idx=[]
   for i,row in enumerate(rows):
    ii=[]
    for j,p in enumerate(row):
     dv=np.array(rows[min(i+1,len(rows)-1)][j])-rows[max(i-1,0)][j];du=np.array(row[(j+1)%N])-row[j-1];normal=np.cross(du,dv);center=R[i][:3];rad=np.array(p)-center
     if normal@rad<0:normal=-normal
     normal/=max(1e-11,np.linalg.norm(normal));brightness=float(.96+.13*(j/N-.5))
     ii.append(m.pt(p,normal,np.array(col)*brightness))
    idx.append(ii)
    if i:
     for j in range(N):m.tri(idx[i-1][j-1],ii[j-1],ii[j]);m.tri(idx[i-1][j-1],ii[j],idx[i-1][j])
   for jj in [0,len(rows)-1]:
    for j in range(1,N-1):m.tri(idx[jj][0],idx[jj][j],idx[jj][j+1])
  top=(33,64,87)if not lower else(153,182,197)
  foil([(-.128,.155,.008,.131,.028),(-.145,.206,.008,.111,.021),(-.164,.255,.009,.080,.015),(-.20,.305,.01,.058,.011),(-.226,.337,.011,.035,.007),(-.243,.363,.011,.017,.004),(-.248,.377,.012,.003,.0015)],'v',top)
  for s in [-1,1]:
   foil([(.126,-.026,.10*s,.084,.027),(.098,-.043,.146*s,.078,.024),(.065,-.076,.209*s,.068,.021),(.02,-.102,.254*s,.052,.016),(-.044,-.139,.299*s,.040,.011),(-.097,-.146,.320*s,.025,.006),(-.12,-.153,.328*s,.003,.0018)],'h',A.mix(top,((120,153,162) if lower else (97,141,157)),(.24 if lower else .79)))
   foil([(-.806,-.060,.010*s,.065,.018),(-.821,-.058,.056*s,.077,.020),(-.851,-.052,.110*s,.082,.020),(-.89,-.037,.166*s,.073,.017),(-.921,-.022,.216*s,.055,.013),(-.952,-.014,.253*s,.031,.009),(-.963,-.010,.27*s,.006,.003)],'h',A.mix(top,(112,148,159),.16))
   m.oval((.364,.011,.128*s),(.011,.009,.006),(19,40,51),10,4)
   # Blunt rostral groove, extends from lower jaw into cheek. Thin stripe belongs to the animal.
   m.tube([(.378,-.011,.118*s,.002,.002),(.416,-.025,.096*s,.004,.0043),(.455,-.039,.063*s,.0045,.004),(.499,-.041,.049*s,.004,.0035),(.543,-.044,.049*s,.003,.0028),(.594,-.048,.040*s,.0022,.002)],(42,70,83),8)
  # Arching across the shoulder is anatomical, not a disconnected tilted headpiece.
  # The upper swimmer banks with a visibly downward rostrum as its dorsal ridge catches light.
  arch=(.124 if not lower else .063)
  m.warp(lambda p:(p[0],p[1]+.032*math.exp(-((p[0]+.12)/.40)**2)-arch*smooth((p[0]-.04)/.66),p[2]))
  if lower:m.warp(lambda p:(p[0],p[1]*.80,p[2]*.88))
  else:m.warp(lambda p:(p[0],p[1]*.93,p[2]))
  m.bounds_radius=1.05;return m
 sc=A.Scene(d);delmesh=['hero-dolphin','hero-dolphin-flukes','hero-dolphin-silver','hero-dolphin-silver-flukes'];d['meshes']=[m for m in d['meshes'] if m['id']not in delmesh];d['skin']=[w for w in d.get('skin',[]) if w['mesh']not in delmesh]
 for j,mid in enumerate(['hero-dolphin','hero-dolphin-silver']):
  m=make(j);sc.mesh(mid,m);scale=sc.scale[mid];root=next(o for o in d['objects']if o['id']==f'hero-dolphin-{j}');flex=next(o for o in d['objects']if o['id']==f'hero-dolphin-{j}-flex')
  sz=[1.79,1.72][j];root['size']=A.rd([2*sz*scale]*3);root['surface_roughness']=(.46 if j==0 else .43);root['position'][1]-=.16 if j==0 else .13
  # A dash of leftward drift to center the shorter broadside body against the lit portal.
  root['position'][2]-=.20 if j==0 else -.015
  if j==1:
   for k,bank in zip(root['animation']['keys'],[66,52,23,5,0,-3,-4,-3]):
    k['rotation']=A.rd(A.qmul(k['rotation'],A.roll(bank)),6)
   # Place the lower swimmer's body to the right of the doorway; do not cross the
   # physical tank pane/floor. Camera target is a 3-D world transform authored once.
   cam=d['camera'];fw=np.array(A.unit(A.sub(cam['target'],cam['eye'])));right=np.array(A.unit(A.cross(fw,(0,1,0))));up=np.cross(right,fw);e=np.array(cam['eye']);lens=np.tan(np.deg2rad(cam['fov']*.5))
   for k in root['animation']['keys']:
    pp=np.array(root['position'])+k['offset'];q=pp-e;u=.5+.5*(q@right)/(q@fw*lens);v=.5-.5*(q@up)/(q@fw*lens)
    target=A.plane(d,u+.017*(1-smooth(k['tick']/96)),v+.007,pp[0],0);k['offset']=A.rd(np.array(target)-np.array(root['position']))
   for kk,dy in zip(root['animation']['keys'],[.03,.04,.12,.20,.15,.08,.03,.015]):kk['offset'][1]=round(kk['offset'][1]+dy,5)
  track=flex['animation']
  if j==0:track=A.rotations([0,20,42,64,81,105,132,150],lambda i,t:A.pitch([32,25,15,10,13,7,-2,9][i]))
  pivot=(-.20,.063,.01);wt=[round(255*smooth((-.13-p[0])/.63))for p in m.p]
  d['skin'].append(dict(mesh=mid,pivot=A.rd(A.mul(pivot,1/scale)),weights=bytes(wt).hex(),track=track));d['objects'].remove(flex)
 A.compact(d)
 return d
if __name__=='__main__':
 h,base,out=map(Path,sys.argv[1:]);sys.path.insert(0,str(h));import actors as A
 (out/'03.json').write_text(json.dumps(update(json.loads((base/'03.json').read_bytes()),A),separators=(',',':')))
