"""Station's vending interaction: two grounded hind paws with FK-verified authored 2-bone IK,
a slim weighted tail, independently targeted front gestures. No per-camera runtime animation."""
import numpy as np,math
def swap(d,A):
 sc=A.Scene(d);oo={v['id']:v for v in d['objects']};root=oo['hero-reacher'];q0=root['rotation'];s=1.10;keys=root['animation']['keys'];ts=[int(k['tick'])for k in keys]
 for k,lv in zip(keys,[.043,.045,.047,.063,.050,.055,.068,.066,.052]):k['offset'][1]=lv
 def inv(q):return (-q[0],-q[1],-q[2],q[3])
 def unit(v):v=np.array(v,float);return v/max(1.e-10,np.linalg.norm(v))
 def aim(v):
  v=unit(v);x=np.array([1.,0,0]);c=np.dot(x,v)
  if c<-.99999:return A.axis((0,1,0),180)
  return A.unit((*np.cross(x,v),1+c))
 W=[A.qmul(q0,k['rotation'])for k in keys];R=[np.array(root['position'])+k['offset']for k in keys]
 d['meshes']=[v for v in d['meshes']if v['id']not in ['hero-silver-body','hero-silver-tail']]
 # Bevel-less plump thorax. Hip ends near the shoulder of the weight-bearing rather than
 # modeled curled heels inside it. Every limb is a genuine volumetric segment.
 m=A.Mesh();rows=[(-.028,-.014,0,.057,.064),(-.024,.023,0,.076,.071),(-.016,.075,0,.085,.078),(-.003,.135,0,.076,.071),(.007,.20,0,.066,.070),(.018,.258,0,.074,.079),(.033,.308,0,.075,.081),(.051,.351,0,.064,.065),(.074,.384,0,.046,.048)]
 def coat(p,t,u,v):return A.mix((179,183,187),(236,237,233),.45+.42*u+.16*v+.04*math.sin(43*p[1]+5*p[0]))
 m.tube(rows,coat,12);sc.mesh('hero-silver-body',m);root['size']=A.rd([2*s*sc.scale['hero-silver-body']]*3);root['finish']='matte';root['surface_roughness']=.91
 # Physical hind feet to the grassy lane, not a single pair tucked under the belly.
 # Each fixed toe has a distinct floor target across the full clip, including playback loops.
 for j,(sign,footscr)in enumerate([(-1,(.278,.900)),(1,(.311,.902))]):
  suf='near' if sign==1 else'far';HIP=np.array([-.031,.074,.052*sign])*s
  foot=np.array(A.plane(d,*footscr,.045));back=A.qrot(q0,(-.033,0,0));ankle=foot+back+np.array([0.,.034,0]);hips=[r+A.qrot(q,HIP)for r,q in zip(R,W)]
  # Total length is just enough for a straight-standing stretch but knees never reverse.
  reach=max(np.linalg.norm(ankle-h)for h in hips)+.004;l1=reach*.498;l2=reach-l1;upper=[];lower=[]
  for h,q in zip(hips,W):
   v=ankle-h;D=np.linalg.norm(v);e=unit(v);pole=np.array([.23,-.05,.94]) + .12*np.array(A.qrot(q,(1.,.10,.45*sign)));pole=unit(pole-e*np.dot(e,pole))
   proj=(D*D+l1*l1-l2*l2)/(2*D);height=math.sqrt(max(0,l1*l1-proj*proj));knee=h+e*proj+pole*height
   qa=aim(knee-h);qb=aim(ankle-knee);upper.append(A.qmul(inv(q),qa));lower.append(A.qmul(inv(qa),qb))
  for name,L,rad,parent,po,rots in [('thigh',l1,.050,root['id'],HIP,upper),('hock',l2,.030,'hero-thigh-'+suf,(l1,0,0),lower)]:
   m=A.Mesh();shape=[(0,.69),(.15,1.0),(.36,.97),(.60,.77),(.84,.57),(1.,.43)]if name=='thigh'else[(0,.82),(.21,.98),(.43,.81),(.64,.61),(.89,.58),(1.,.49)]
   m.tube([(t*L,0.,0.,rad*rt,rad*rt*.94) for t,rt in shape],coat,8)
   mid='hero-'+name+'-'+suf;sc.mesh(mid,m);n=sc.place(mid,mid,po,1,A.ID,parent,A.rotations(ts,lambda i,t:rots[i]));n.update(finish='matte',surface_roughness=.93)
  m=A.Mesh();m.tube([(-.059,.023,0,.013,.017),(-.040,.021,0,.017,.018),(-.023,.017,0,.017,.019),(.0,.015,0,.018,.021),(.020,.014,0,.014,.022),(.032,.013,0,.010,.019),(.040,.014,0,.005,.009)],lambda p,t,u,v:A.mix((155,162,167),(230,232,227),.25+.56*t+.1*u),8)
  name='hero-planted-foot-'+suf;sc.mesh(name,m);no=sc.place(name,name,foot,1,q0);no.update(finish='matte',surface_roughness=.92)
 # Ensure both paws rise beside the muzzle, then strike the front of the cabinet at the
 # recorded lower contact. Resolve the camera ray against a fixed radial arm reach.
 cam=d['camera'];eyes=np.array(cam['eye'])
 nearUV=[(.273,.651),(.272,.640),(.247,.666),(.225,.669),(.209,.674),(.224,.660),(.229,.614),(.217,.610),(.219,.623)]
 farUV=[(.251,.652),(.248,.646),(.238,.669),(.224,.680),(.213,.683),(.223,.668),(.238,.626),(.233,.628),(.236,.641)]
 # Both limbs have upper-arm and forearm volumes, not two rigid rods. Elbow pole is downward
 # and away from the face. Midshot wrist targets sit in front of the actual dispenser panel.
 a1=.158;a2=.201;armLen=a1+a2;armMeshes=['hero-cat-shoulder','hero-cat-glove']
 for name,L,rad in [(armMeshes[0],a1,.036),(armMeshes[1],a2,.027)]:
  m=A.Mesh();shape=[(0,.53),(.10,.84),(.24,1.),(.52,.86),(.76,.75),(.92,.66),(1,.51)]if name==armMeshes[0]else[(0,.76),(.14,.89),(.35,.81),(.61,.69),(.76,.68),(.84,.96),(.91,1.03),(.97,.88),(1.,.49)]
  m.tube([(f*L,0.,0.,rad*rr,rad*rr*(.88+.18*f))for f,rr in shape],lambda p,t,u,v:A.mix(coat(p,t,u,v),(236,239,235),.42*t),8);sc.mesh(name,m)
 
 for id,arr,sgn in [('hero-paw-2',nearUV,1),('hero-paw-0',farUV,-1)]:
  o=oo[id];o['position']=A.rd((.081*s,.335*s,.064*sgn*s));upperq=[];lowerq=[]
  o['size']=A.rd([2*sc.scale[armMeshes[0]]]*3);o['rotation']=A.ID;o['mesh']='custom:'+armMeshes[0]
  for kk,(q,r,(u,v)) in enumerate(zip(W,R,arr)):
   h=r+A.qrot(q,o['position']);ray=unit(A.camray(cam,u,v));target=eyes+ray*(np.dot(h-eyes,ray)-(.105 if sgn==-1 else .077))
   # Hand on the upper key/screen vs the neighboring coin slot. Their front normals point
   # toward the observer; targets cannot end up through the cabinet as with the far-ray solution.
   if kk in [3,4,5]:
    ob=oo['fridge-coin'];local=(.012 if sgn==1 else -.031,.019 if sgn==1 else -.013,.025 if sgn==1 else .019);contact=np.array(ob['position'])+A.qrot(ob['rotation'],local);weight=[.78,1.,.70][kk-3]
    target=target*(1.-weight)+weight*contact
   v0=target-h;D=np.linalg.norm(v0);e=unit(v0);D=np.clip(D,abs(a1-a2)+.003,armLen-.002);target=h+e*D
   # Forward of roots and further apart about the camera, render both silhouette palms at onset.
   side=np.array(A.qrot(q,(0,0,.36*sgn)));reachWeight=[.05,.05,.52,.86,1.,.78,.34,.02,.02][kk]
   # A forward-moving elbow at contact makes a single gentle shoulder/wrist curve.
   # Its articulation is mostly along depth, rather than an elbow pointing straight down.
   b=(1-reachWeight)*np.array([.16,-.92,.35])+reachWeight*np.array([.29,.025,1.18])+side
   pole=unit(b-e*np.dot(e,b))
   ab=(D*D+a1*a1-a2*a2)/(2*D);elbow=h+e*ab+pole*math.sqrt(max(0.,a1*a1-ab*ab));qa=aim(elbow-h);qb=aim(target-elbow)
   upperq.append(A.qmul(inv(q),qa));lowerq.append(A.qmul(inv(qa),qb))
  o['animation']=A.rotations(ts,lambda i,t:upperq[i]);o['finish']='matte';o['surface_roughness']=.92
  kid=sc.place('hero-forefinger-'+str(sgn+1),armMeshes[1],(a1,0,0),1,A.ID,id,A.rotations(ts,lambda i,t:lowerq[i]));kid['surface_roughness']=.93
 d['meshes']=[m for m in d['meshes'] if m['id']!='hero-silver-arm']
 # Light, tapered tail with a gradual downward hook, independent of the torso's leaning motion.
 m=A.Mesh();m.tube([(0,0,0,.026,.028),(-.040,.005,0,.027,.028),(-.095,.012,.006,.024,.024),(-.149,.014,.018,.022,.023),(-.201,.011,.027,.018,.02),(-.259,-.002,.039,.015,.017),(-.299,-.028,.048,.012,.014),(-.332,-.059,.055,.009,.010),(-.343,-.080,.061,.005,.006)],coat,8)
 mid='hero-silver-tail';sc.mesh(mid,m);tt=oo['hero-reacher-tail'];tt.update(position=A.rd(np.array([-.063,.066,.009])*s),size=A.rd([2*s*sc.scale[mid]]*3),rotation=A.ID,finish='matte',surface_roughness=.92)
 tailRot=[];angles=[3,0,-3,2,9,12,7,4,1]
 for q,ang in zip(W,angles):tailRot.append(A.qmul(inv(q),A.qmul(q0,A.qmul(A.yaw(-6),A.pitch(ang)))))
 tt['animation']=A.rotations(ts,lambda i,t:tailRot[i]);A.compact(d)
 # Taper the hanging upper-cat limb into a narrow cream toe; all original joint weights
 # and topology retained. Tiny sRGB correction still keeps the tabby rings around the arm.
 mm=next(m for m in d['meshes']if m['id']=='hero-ginger-draped');raw=np.frombuffer(bytes.fromhex(mm['v12']),np.uint8).copy().reshape(-1,12);P=raw[:,:6].copy().view('<i2').astype(float)/32767
 if len(P)==200:
  for i in range(11):
   sl=slice(i*18,(i+1)*18);c=P[sl].mean(0);alpha=.86-.22*i/10;P[sl]=c+(P[sl]-c)*alpha
   ribs=np.asarray([.96,.78,1.,.47,.94,.54,.77,.91,1.,1.,1.])
   flank=.84+.16*np.cos(2*np.pi*np.arange(18)/18.+.9)[:,None]
   raw[sl,9:12]=np.rint(raw[sl,9:12]*(1.-(1.-ribs[i])*flank)).clip(0,255).astype(np.uint8)
   if i>=7:raw[sl,9:12]=np.rint(raw[sl,9:12]*(.76 if i==7 else .42)+np.array([239,218,184])*(.24 if i==7 else .58)).astype(np.uint8)
  oo['hero-tabby-paw'].update(finish='matte',surface_roughness=.95)
  raw[:,:6]=np.round(P*32767).clip(-32767,32767).astype('<i2').view(np.uint8).reshape(-1,6);mm['v12']=raw.tobytes().hex()
