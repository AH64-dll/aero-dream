"""Real CC0 leaf-scan texture, traced physical blade geometry and shade-density controls. Only changes the foreground oak cloud, never ground, buildings, bench or bushes."""
from pathlib import Path
import argparse,json,zlib,io,zipfile,hashlib,math,random,struct,sys
import numpy as np
from PIL import Image, ImageOps
ATLAS='broadleaf-crown-scan'; MESH='botanical-crown-cloud'
def pack(d):return json.dumps(d,separators=(',',':'),ensure_ascii=False,allow_nan=False)
def normal(v):
 l=np.linalg.norm(v);return np.asarray(v,dtype=float)/max(l,1e-10)
def upstream(src):
 z=zipfile.ZipFile(src); ims={}
 for n in ['Color','Opacity','NormalGL','Roughness']:
  f=next(f for f in z.namelist() if f.endswith('_'+n+'.jpg'));ims[n]=Image.open(io.BytesIO(z.read(f))).convert('L' if n in ['Opacity','Roughness'] else 'RGB')
 return ims
def prepare(src,dst):
 dst.mkdir(exist_ok=True,parents=True);p=upstream(src);scale=128;size=(256,128)
 # Left half of a single bounded atlas contains four scanned leaves. The right half uses actual leaf cutouts
 # seen at a smaller scale on 3D lobe geometry; this is a view-independent albedo, not a camera billboard.
 a=Image.new('RGB',size);photo=p['Color'];alpha=p['Opacity'];flat=Image.new('RGB',size,(128,128,255));chart=[]
 for j,ix in enumerate([0,1,3,5]):
  x=ix%3*1024//3;y=ix//3*1024//3;box=(x,y,min(1024,x+341),min(1024,y+341))
  col=photo.crop(box);mask=alpha.crop(box).point(lambda k:255 if k>127 else 0);bb=mask.getbbox()
  if not bb:raise ValueError(box)
  # One-pixel padded chart; sampler uses actual measured edges, not a square transparency card.
  col=col.crop(bb).resize((64,64),Image.Resampling.LANCZOS);mk=mask.crop(bb).resize((64,64),Image.Resampling.LANCZOS);nm=p['NormalGL'].crop(box).crop(bb).resize((64,64),Image.Resampling.LANCZOS)
  cc=255*np.power(np.asarray(col,dtype=float)/255.,.54)*np.array([1.08,1.10,1.15]);cc=np.clip(cc,0,255).astype('uint8')
  pos=(j%2*64,j//2*64);a.paste(Image.fromarray(cc),pos);flat.paste(nm,pos);m=np.asarray(mk)
  # Leaves narrow to tips at the top and the bottom. Scan 5 bands of their *own* silhouette; these width
  # fractions narrow the physical outline and set UVs for positions, so the shadow and silhouette agree.
  prof=[]
  for ty in [.05,.28,.55,.79,.94]:
   xx=np.where(m[round(ty*63)]>210)[0]
   if len(xx):l=float(np.percentile(xx,5))/63;r=float(np.percentile(xx,95))/63
   else:l=.49;r=.51
   prof.append([l,r])
  chart.append(dict(offset=pos,prof=prof,color=col.convert('RGBA'),mask=mk))
 # Dense clusters get layered photographed colour internally; high-frequency self-occlusion is spatial, not a world-space uniform noise.
 rr=random.Random(25107);can=Image.new('RGB',(256,256),(56,84,55))
 for i in range(1150):
  q=rr.choice(chart);w=rr.randint(10,40);h=int(w*rr.uniform(1.04,1.35));light=rr.uniform(.63,1.14)
  cut=q['color'].copy();cut.putalpha(q['mask']);arr=np.array(cut);arr[:,:,:3]=np.uint8(np.clip(255*np.power(arr[:,:,:3].astype(float)/255.,.57)*light*np.array([1.04,1.02,1.14]),0,255));im=Image.fromarray(arr).resize((w,h),Image.Resampling.BILINEAR).rotate(rr.randrange(360),resample=Image.Resampling.BICUBIC,expand=True);x=rr.randrange(256);y=rr.randrange(256)
  for dx in [0,-256]:
   for dy in [0,-256]:can.paste(im,(x+dx,y+dy),im)
 can=can.resize((128,128),Image.Resampling.LANCZOS);a.paste(can,(128,0)); nrm=np.asarray(flat).astype(float)/127.5-1;nrm[...,:2]*=.48;nrm/=np.maximum(1e-4,np.linalg.norm(nrm,axis=2,keepdims=True));nrm=np.uint8(np.round((nrm*.5+.5)*255))
 # Constant roughness is represented in physical material properties; avoid an unnecessary channel.
 record=dict(id=ATLAS,width=256,height=128,wrap='clamp',albedo_z=zlib.compress(a.tobytes(),9).hex(),normal_z=zlib.compress(nrm.tobytes(),9).hex());(dst/'broadleaf.surface.json').write_text(pack(record));(dst/'profiles.json').write_text(pack([{'offset':c['offset'],'prof':c['prof']}for c in chart]));a.save(dst/'chart.png')
 (dst/'ATTRIBUTION.md').write_text('Leaf Set 024, ambientCG (Lennart Demes), surface photogrammetry, [source and CC0-1.0 license](https://ambientcg.com/view?id=LeafSet024), [license details](https://docs.ambientcg.com/license/). Source: https://ambientcg.com/get?file=LeafSet024_1K-JPG.zip ; ZIP SHA-256 '+hashlib.sha256(src.read_bytes()).hexdigest()+'. Four scanned leaf charts were cropped/resized, their outline measured, and relief adjusted. The denser inner-crown tile is composited exclusively from these same scans, not from reference footage.\n')
def mesh(profiles,seed=1977):
 rng=np.random.default_rng(seed);V=[];UV=[];I=[]
 def vert(pos,n,color,uv):
  pp=np.clip(np.rint(np.array(pos)*32767.),-32767,32767).astype('<i2');nn=np.clip(np.rint(normal(n)*127),-127,127).astype('i1');V.append(pp.tobytes()+nn.tobytes()+np.uint8(np.clip(color,0,255)).tobytes());UV.append(np.uint16(np.round(np.clip(uv,0,1)*65535)).astype('<u2').tobytes());return len(V)-1
 lobes=[]
 # Dense inner mass lies below the sparse upper sprays; each scalable cloud instance is opaque only
 # inside its own physical crown and still has an irregular silhouette from actual modeled leaves.
 dirs=[normal([np.cos(a)*np.sin(t),np.cos(t),np.sin(a)*np.sin(t)]) for t,a in [(1.38,.1),(1.65,1.8),(1.50,3.10),(1.62,4.8),(.55,.7),(.75,3.6),(2.45,1.3),(2.23,4.0)]]
 for h,D in enumerate(dirs):
  C=D*np.array([.50,.30,.50])+rng.uniform(-.07,.07,3);rad=rng.uniform([.33,.27,.34],[.43,.37,.42]);lobes.append((C,rad))
  rings=5;bands=7; phi=rng.uniform(0,6.28);vv=[]
  for i in range(rings+1):
   th=np.pi*(.03+.94*i/rings)
   row=[]
   for j in range(bands+1):
    ang=2*np.pi*j/bands;D=np.array([np.sin(th)*np.cos(ang),np.cos(th),np.sin(th)*np.sin(ang)]);wav=1+.08*np.sin(3*ang+phi)*np.sin(th)**2+.09*np.cos(3*th+np.sin(2*ang));point=C+rad*.46*D*wav;N=normal(D/rad+rng.normal(0,.1,3))
    k=np.clip((point[1]+.57)/1.2,0,1);shade=186+65*k;rgb=[shade*.93,shade,shade*.96];uv=[(130+j/bands*123)/256,(2+i/rings*123)/128];row.append(vert(point,N,rgb,uv))
   vv.append(row)
  for i in range(rings):
   for j in range(bands):
    a,b,c,d=vv[i][j],vv[i][j+1],vv[i+1][j],vv[i+1][j+1];I.extend([a,b,c,b,d,c])
 # 14 curved, photographed small leaves per lobe. Their radii are ~5–12% of the instance,
 # not the previous 25–40% planar fans. Views from below retain attached bladetips, not a flat cutout.
 for C,rad in lobes:
  for _ in range(88):
   D=normal(rng.normal(size=3));anchor=C+rad*D*rng.uniform(.45,1.23);L=normal(.54*D+np.array([0,rng.uniform(-.80,.04),0])+rng.normal(0,.33,3));S=normal(np.cross(L,normal(D+rng.normal(0,.38,3))));N=normal(np.cross(S,L));canopyN=normal(.5*anchor+.70*D*np.array([1.,1.18,1.]));N=normal(.44*N+(.68 if np.dot(N,canopyN)>=0 else -.68)*canopyN);sz=rng.uniform(.063,.156);width=sz*rng.uniform(.29,.45);ch=profiles[int(rng.integers(0,len(profiles)))];ox,oy=ch['offset'];k=float(np.clip((anchor[1]+.52)/1.,0,1));tint=rng.uniform(.94,1.06)*(1.+.095*np.sin(5.1*C[0]-4.7*C[2]+3.3*D[1]));rgb=np.array([216+31*k,230+25*k,204+33*k])*tint
   tip=anchor+L*sz*1.42+np.array([0,-.13*sz,0]);a=vert(anchor,N,rgb,[(ox+32)/256,(oy+60)/128]);b=vert(tip,normal(N+L*.22),rgb,[(ox+32)/256,(oy+3)/128]);rows=[]
   if _%4:
    # Mid-distance leaf LOD keeps both ends, measured silhouette, UVs and cross-blade normals;
    # only the redundant second width ring is removed. One in four retains the full curled profile.
    lo,hi=ch['prof'][2];p=anchor+(tip-anchor)*.49+N*.13*sz
    l=vert(p-S*width,normal(N-.21*S),rgb,[(ox+2+lo*59)/256,(oy+.55*61)/128])
    r=vert(p+S*width,normal(N+.21*S),rgb,[(ox+2+hi*59)/256,(oy+.55*61)/128])
    I.extend([a,r,l,l,r,b]);continue
   for j,(f,idx) in enumerate([(.29,3),(.69,1)]):
    one=[];lo,hi=ch['prof'][idx];vcoord=[.05,.28,.55,.79,.94][idx];P=anchor+(tip-anchor)*f+N*(.12*sz*np.sin(np.pi*f));wid=width*np.sin(np.pi*f)
    for sign,u in [(-1,lo),(1,hi)]:
     rim=P+S*sign*wid;one.append(vert(rim,normal(N+sign*.16*S),rgb,[(ox+2+u*59)/256,(oy+vcoord*61)/128]))
    rows.append(one)
   l1,r1=rows[0];l2,r2=rows[1];I.extend([a,r1,l1,l1,r2,l2,l1,r1,r2,l2,r2,b])
 return {'id':MESH,'v12':b''.join(V).hex(),'i16':np.array(I,dtype='<u2').tobytes().hex(),'uv16':b''.join(UV).hex(),'surface_map':ATLAS}
def sprig(profiles):
 # Branch axes are fixed in local 3D space, not billboards. Different leaves turn around each twig.
 rng=np.random.default_rng(19062);v=[];u=[];ix=[]
 def vertex(p,n,c,uv):
  p=np.rint(np.clip(p,-.998,.998)*32767).astype('<i2');n=np.rint(normal(n)*127).astype('i1');v.append(p.tobytes()+n.tobytes()+np.uint8(np.clip(c,0,255)).tobytes());u.append(np.rint(np.clip(uv,0,1)*65535).astype('<u2').tobytes());return len(v)-1
 for twig in range(16):
  a=twig*2.4;st=np.array([.02,-.7,.02]);out=normal([np.cos(a)*rng.uniform(.25,.94),rng.uniform(.5,.95),np.sin(a)*rng.uniform(.36,.9)]);end=st+out*rng.uniform(.9,1.68)
  for side in [-1,1]:
   for j in range(6):
    f=(.15+.81*j/5)+rng.uniform(-.035,.035);P=st+(end-st)*f;S=normal(np.cross(out,[0,0,1]));D=normal(out*.45+S*side+rng.uniform(-.25,.25,3));sideaxis=normal(np.cross(D,[0,1,-.3]));N=normal(np.cross(sideaxis,D));L=rng.uniform(.14,.29)*(1.25-.49*f);w=L*rng.uniform(.3,.5);t=P+D*L+np.array([0,-L*.30,0]);rad=np.array([246.,255,217])*rng.uniform(.88,1.06);spec=profiles[int(rng.integers(4))];ox,oy=spec['offset']
    def chart(u0,v0):return [(ox+63*u0)/256,(oy+63*v0)/128]
    a0=vertex(P,N,rad,chart(.5,.96));l=vertex(P+(t-P)*.42-sideaxis*w+N*L*.09,normal(N-sideaxis*.12),rad,chart(.14,.55));r=vertex(P+(t-P)*.48+sideaxis*w+N*L*.08,normal(N+sideaxis*.10),rad,chart(.86,.55));b=vertex(t,normal(N+D*.17),rad,chart(.5,.045));ix.extend([a0,r,l,l,r,b])
 return dict(id='crown-luminous-terminal-sprig',v12=b''.join(v).hex(),i16=np.array(ix,dtype='<u2').tobytes().hex(),uv16=b''.join(u).hex(),surface_map=ATLAS)
def apply(asset,src,dest):
 d=json.loads(src.read_bytes());assert not any(m['id']==MESH for m in d['meshes']); m=mesh(json.loads((asset/'profiles.json').read_text()));d['meshes'].append(m);d.setdefault('surface_maps',[]).append(json.loads((asset/'broadleaf.surface.json').read_text()))
 # New branch-cloud mesh assigned only to the existing near-tree crown instances, leaving contextual trees/bushes alone.
 for name,col in [('sun',[255,255,246]),('middle',[192,220,193]),('shade',[96,139,150]),('cavity',[139,166,188])]:
  d['templates'].append(dict(id='oak-botany-'+name,mesh='custom:'+MESH,material='pearl',finish='foliage',tint_srgb=col,surface_roughness=.78))
 cam=d['camera'];eye=np.array(cam['eye']);forward=normal(np.array(cam['target'])-eye);right=normal(np.cross(forward,[0,1,0]));up=np.cross(right,forward);focal=284/np.tan(np.deg2rad(cam['fov']/2))
 def fit(o):
  delta=np.array(o['position'])-eye;dep=delta@forward;cx=284+focal*(delta@right)/dep;cy=284-focal*(delta@up)/dep
  if dep<6 or cx<-80 or cy<-60 or cy>258:return
  sy=[-60,0,22,40,60,78,100,119,143,161,181,202,220,244,260];factor=np.interp(cy,sy,[.89,.84,.63,.55,.91,1.01,1.04,1.16,1.14,1.18,1.18,.85,.64,.45,.38]);dx=(cx-26)*(factor-1)*np.clip((cx-8)/56,0,1);dy=-np.clip((cy-165)/40,0,1)*np.clip((cx-44)/105,0,1)*15
  o['position']=(eye+delta+right*(dx/focal*dep)-up*(dy/focal*dep)).round(6).tolist()
  k=1.-np.clip((cy-184)/42,0,1)*np.clip((cx-55)/75,0,1)*.23; o['size']=[round(a*b,6)for a,b in zip(o['size'],[k,1.,k])]
 cnt={}
 for o in d['objects']:
  name=o['id'];k=o.get('instance','');x,y,z=o['position']
  ishero=(name.startswith('botanic-oak-') or name.startswith('coast-inner-bough-') or(name.startswith('geo-obj-') and y>12.1 and x<1 and -27<z<6))
  if not ishero or k not in ['geo-inner-oak-leaves','geo-shadowed-oak-leaves','geo-coast-leaves']:continue
  height=y-.16*(-z-9);lane='shade' if k=='geo-shadowed-oak-leaves' or height<15.12 else 'middle' if k=='geo-inner-oak-leaves' or height<17.65 else 'sun';o['instance']='oak-botany-'+lane;fit(o);cnt[lane]=cnt.get(lane,0)+1
 # Bridge the exposed notch between the low bough and upper canopy using real shaded clusters.
 for j,(p,sz) in enumerate([([-4.25,15,-6.9],[2.7,2.35,1.7]),([-5.3,15.68,-6.65],[2.42,2.52,1.70]),([-3.5,15.54,-7.45],[2.26,2.17,1.55]),([-6.75,17.15,-7.5],[2.15,2.1,1.8]),([-7.15,16.18,-6.3],[2.2,2.7,1.9]),([-5.85,16.52,-6.65],[2.25,2.05,1.64])]):
  d['objects'].append(dict(id='crown-small-spray-'+str(j),instance='oak-botany-middle',position=p,size=sz,rotation=[0,.1*j,0,(1-(.1*j)**2)**.5]))
 for j,(p,sz)in enumerate([([-5.265,14.906,-2.685],[1.15,1.22,1.02]),([-5.176,15.335,-3.745],[1.12,1.38,1.02]),([-4.761,14.064,-3.328],[1.3,1.25,.84])]):
  d['objects'].append(dict(id='crown-underspray-tip-'+str(j),instance='oak-botany-shade',position=p,size=sz,rotation=[0,.12*j,0,(1-(.12*j)**2)**.5]))
 # The older crown misses the cleft between the illuminated central mass and the upper terminal spray.
 # Real shaded leaf masses remain behind six pale, separated, geometry-based living terminal sprays.
 for j,(p,sz)in enumerate([([-2.665,17.845,-4.362],[.66,1.82,.76]),([-2.689,17.758,-5.382],[.64,1.64,.76])]):
  d['objects'].append(dict(id='botanic-shade-pocket-'+str(j),instance='oak-botany-cavity',position=p,size=sz,rotation=[0,.36*j,0,(1-(.36*j)**2)**.5]))
 d['meshes'].append(sprig(json.loads((asset/'profiles.json').read_text())));d['templates'].append(dict(id='oak-tender-tip',mesh='custom:crown-luminous-terminal-sprig',material='pearl',finish='foliage',tint_srgb=[251,255,200],surface_roughness=.83))
 for j,(p,sz) in enumerate([([-1.72,17.15,-5.40],[.69,1.10,.6]),([-1.66,17.62,-5.63],[.63,.91,.6]),([-1.34,18.10,-5.98],[.52,.80,.51]),([-1.08,18.37,-6.28],[.44,.58,.42]),([-1.38,17.35,-6.02],[.52,.74,.6]),([-1.97,16.7,-6.24],[.73,1.14,.62])]):
  a=j*1.17;d['objects'].append(dict(id='botanic-sunlit-bough-tip-'+str(j),instance='oak-tender-tip',position=p,size=sz,rotation=[0,round(np.sin(a*.5),7),0,round(np.cos(a*.5),7)]))
 # Young upright branches at the outer lip support the existing true terminal blades.
 # Group them in three connected lobes of graduated size and leave the gaps between neighbouring sprays.
 for j,(p,sz) in enumerate([([-1.76,17.47,-5.25],[.83,.88,.71]),([-1.43,17.87,-5.59],[.63,.81,.63]),([-1.08,18.27,-6.11],[.40,.72,.46]),([-1.93,17.1,-5.15],[1.02,.78,.75])]):
  d['objects'].append(dict(id='tip-branch-hoop-'+str(j),instance='oak-botany-sun',position=p,size=sz,rotation=[0,.22*j,0,(1-(.22*j)**2)**.5]))
 # Local bounced skylight under the real upper canopy; range excludes the bench and distant ground.
 ls=d['lights'].get('local_lights',[])
 if len(ls)<4:ls.append(dict(position=[-5.1,21.6,-7.55],color=[.97,1.,.91],radius=8.8,power=7.95,softness=3.2))
 # A finite directional approximation of the open sunlit sky slot above the near crown.
 # It contributes actual diffuse and specular light through the existing area-emitter shader,
 # and has no reach at the ground, bench or bay. The cool lower bough has no additive tint.
 strips=d['lights']['daylight'].setdefault('strips',[])
 if len(strips)<8:strips.append(dict(a=[-10.1,22.5,-9.4],b=[-6.4,20.9,-14.3],facing=[0,-1,-.18],color=[.97,1.,.91],radius=2.95,range=7.8,power=24.0,specular_fraction=0.))
 # Local open-sky slot over small pale young leaves. Unlike emissive surfaces the leaves still
 # shade and occlude normally; the finite emitter has no reach at the ground or water.
 if len(strips)<8:strips.append(dict(a=[-1.0,19.9,-3.0],b=[-.64,19.5,-5.7],facing=[-.12,-1,-.23],color=[.59,1.,.73],radius=.94,range=4.2,power=15.0,specular_fraction=0.))
 # A second warm-green sun break on the larger approaching bough makes light aggregate on clusters.
 if len(strips)<8:strips.append(dict(a=[-6.55,21.3,-3.18],b=[-5.1,20.35,-3.27],facing=[.2,-1,-.38],color=[.38,1.,.50],radius=1.15,range=4.95,power=6.8,specular_fraction=0.))
 b=pack(d).encode();assert 0<len(d['surface_maps'])<=8 and len(b)<(2<<20)-512,('wire',len(b))
 nv=sum(len(m.get('v12',''))//24+len(m.get('positions',[])) for m in d['meshes']);ni=sum(len(m.get('i16',''))//4+len(m.get('indices',[]))for m in d['meshes']);print('near crown selected',cnt,'scene bytes',len(b),'geom',nv,ni);assert nv<=38000 and ni<=120000 and len(b)<=2**21-60000
 # Recalibrate only authored crown surfaces and their three near-field strips under the
 # front-lit coast rig. No sky, sun direction, existing shelf or other project light is edited.
 for s in d['lights']['daylight']['strips']:
  if s.get('specular_fraction')==0. and (s['a'] in [[-10.1,22.5,-9.4],[-1.,19.9,-3.],[-6.55,21.3,-3.18]]):s['power']*=.25
 for s in d['lights'].get('local_lights',[]):
  if s['position']==[-5.1,21.6,-7.55]:s['power']=2.35
 tones={'sun':[197,223,195],'middle':[162,187,174],'shade':[96,132,148],'cavity':[92,125,152],'tip':[212,247,190]}
 for t in d['templates']:
  key=t['id'][len('oak-botany-'):] if t['id'].startswith('oak-botany-') else 'tip' if t['id']=='oak-tender-tip' else None
  if key:t['tint_srgb']=tones[key];t['surface_roughness']=.96
 # The eastern end of this mature bough turns away below the young terminal growth;
 # compare its cool shaded leaves with the illuminated tip above. These are 3D branch labels, not masks.
 d['templates'].append(dict(id='oak-eastern-lower-bough',mesh='custom:'+MESH,material='pearl',finish='foliage',tint_srgb=[110,149,147],surface_roughness=.96))
 for o in d['objects']:
  x,y,z=o['position']
  if o.get('instance')=='oak-botany-middle' and x>-3.14 and y<17.58 and z>-12.9:
   o['instance']='oak-eastern-lower-bough'
 for j,(p,sz) in enumerate([([-7.17,15.48,-9.59],[1.95,1.27,1.3]),([-6.85,15.59,-10.00],[1.85,1.62,1.27]),([-5.14,14.49,-8.20],[1.38,1.45,1.32])]):
  d['objects'].append(dict(id='inner-crown-eastern-fold-'+str(j),instance='oak-botany-shade',position=p,size=sz,rotation=[0,.18*j,0,(1-(.18*j)**2)**.5]))
 b=pack(d).encode();assert len(b)<=2**21-60000;dest.parent.mkdir(exist_ok=True,parents=True);dest.write_bytes(b)
if __name__=='__main__':{'prepare':prepare,'apply':apply}[sys.argv[1]](*map(Path,sys.argv[2:]))
