"""Restore native mesh UVs and part-local Mint PBR materials; no picture-space overlays.
Usage python actorcoat.py <hero_freeze_root> <B16-or-later-scenes> <output-scenes>
Works on scene copies; preserve all independently authored nonactor changes.
"""
import numpy as np, json,sys,struct,io,zlib,math,collections
from PIL import Image,ImageDraw
from pathlib import Path
hero,base,out=map(Path,sys.argv[1:4]); out.mkdir(parents=True,exist_ok=True)
sys.path.insert(0,str(hero));import actors as A
def glb(name):
 b=(hero/'licensed'/f'{name}.glb').read_bytes();n=struct.unpack_from('<I',b,12)[0];d=json.loads(b[20:20+n]);blob=b[28+n:]
 def bv(i):
  v=d['bufferViews'][i];offs=v.get('byteOffset',0);return blob[offs:offs+v['byteLength']]
 def a(i):
  q=d['accessors'][i];nc={'VEC3':3,'VEC2':2,'SCALAR':1}[q['type']];return np.frombuffer(bv(q['bufferView']),{5126:'<f4',5125:'<u4',5123:'<u2'}[q['componentType']],q['count']*nc,q.get('byteOffset',0)).reshape(-1,nc)
 p=d['meshes'][0]['primitives'][0];tx=[Image.open(io.BytesIO(bv(d['images'][t['source']]['bufferView']))).convert('RGB') for t in d['textures']]
 return a(p['attributes']['POSITION']).astype(float),a(p['attributes']['TEXCOORD_0']).astype(float),a(p['indices']).reshape(-1,3),tx

def maps(ID,tx,sz,variant):
 # Last four texels are a white patch for authored mouth interior/teeth overlays. A two
 # texel gutter isolates it even under bilinear sampling; all source islands retain their UV.
 rec=dict(id=ID,width=sz,height=sz,wrap='clamp')
 for k,im,tail in zip(['albedo_z','orm_z','normal_z'],tx,[(255,255,255),(255,185,0),(128,128,255)]):
  im=im.resize((sz-5,sz),Image.Resampling.LANCZOS);q=np.array(im).astype(float)
  if k=='albedo_z':
   if variant=='shiba': # photographic source albedo, hue-adjusted to the chestnut coat
    b=np.clip((q[:,:,0]-q[:,:,2]-49)/83,0,1);v=np.stack([22*b,14*b,-8*b],2);q=q+v; q[:,:,0]+=6*b; q[:,:,1]*=(1-.06*b);q[:,:,2]*=(1-.32*b)
   if variant=='ginger':q=(q-127)*1.13+127+[7,3,-1]
  if k=='orm_z':q[:,:,2]=0 # animals/dish enamel are dielectric even if source pack has bright blue unused channel
  im=Image.fromarray(q.clip(0,255).astype(np.uint8));dst=Image.new('RGB',(sz,sz),tail);dst.paste(im,(0,0));dst.paste(im.crop((sz-6,0,sz-5,sz)),(sz-5,0));rec[k]=zlib.compress(dst.tobytes(),9).hex()
 return rec
def source_tris(mesh,mask,P,T,UV,cells,localSpace):
 # Re-identify the original UV corner before quantization; approximate rest-surface UVs only
 # within a single continuous uv neighborhood. Never average across atlas chart boundaries.
 tri=T[mask];used=np.unique(tri);_,grp=np.unique(np.round(P[used]/cells).astype(int),axis=0,return_inverse=True)
 g=np.zeros(len(P),int);g[used]=grp;mapped=g[tri];mapping=collections.defaultdict(collections.deque)
 for m,f in zip(mapped,tri):
  if len(set(m))==3:mapping[tuple(m)].append(f)
 bind=np.stack([np.bincount(grp,weights=k)/np.bincount(grp) for k in P[used].T],1)
 return mapping,bind
def restore(d,mid,mp,ln,uv,mapid,sz):
 m=next(m for m in d['meshes'] if m['id']==mid)
 bind=ln;ln=len(bind)
 b=np.frombuffer(bytes.fromhex(m['v12']),np.uint8).reshape(-1,12)
 ix=np.frombuffer(bytes.fromhex(m['i16']),'<u2').reshape(-1,3)
 new=[];uacc=[];usum=[];sidx=[];mapped=0;fallback=0;vids={};node_indices=[]
 for tri in ix:
  Q=mp.get(tuple(tri));is_mapped=bool(Q)
  if is_mapped: U=uv[Q.popleft()];mapped+=1
  else:
   if np.all(tri<ln):raise ValueError(f'Unknown source triangle {mid} {tri}')
   U=np.array([[1,.5]]*3);fallback+=1
  for old,q in zip(tri,U):
   quad=tuple(np.floor(q*17).astype(int)) if is_mapped else (-1,-1)
   key=(old,*quad)
   if key not in vids:
    idx=len(new);vids[key]=idx;new.append(b[old].copy());sidx.append(old);uacc.append(np.zeros(2,float));usum.append(0)
    if is_mapped:
     new[-1][9:12]=255
     if mid.startswith('hero-mint-shiba'):
      # Natural shaded ruff at the throat, left below the cream cheeks even at maximum
      # head extension. Source coat textures supply its microdetail.
      xx,yy,zz=bind[old];sm=lambda t: max(0,min(1,t))**2*(3-2*max(0,min(1,t)))
      mask=math.exp(-1.13*((xx-.473)/.216)**2-1.21*((yy-(.208-.40*(xx-.46)+.05*sm((abs(zz)-.038)/.12)))/.179)**2)*sm((yy+.034)/.099)
      new[-1][9:12]=np.array([255-213*mask,255-206*mask,255-187*mask]).clip(0,255)

   idx=vids[key];uacc[idx]+=q;usum[idx]+=1;node_indices.append(idx)
 U=np.array(uacc)/np.array(usum)[:,None];non=np.array([i for i,k in enumerate(vids) if k[1]<0],dtype=int);U[:,0]=(U[:,0]*(sz-5))/sz
 if len(non):U[non]=[1.0,.5]
 m['uv16']=np.rint(U.clip(0,1)*65535).astype('<u2').tobytes().hex();m['surface_map']=mapid
 m['i16']=np.array(node_indices,'<u2').tobytes().hex();m['v12']=np.array(new,np.uint8).tobytes().hex()
 for w in d.get('skin',[]):
  if w['mesh']==mid:w['weights']=np.frombuffer(bytes.fromhex(w['weights']),np.uint8)[sidx].tobytes().hex()
 print(mid,'textured faces',mapped,'authored interior',fallback,'vertices old/new',len(b),len(new))
def shape_shiba(d):
 # Use an anatomically retargeted original CC0 mesh. Pose in source coordinates, prior to all
 # packing and skin weights. Orig Atlas ID paths (both upper/jaw) are unchanged.
 import subprocess
 p=Path(__file__).parent/'pose_shiba.py';tid=out/'.pose.json'
 subprocess.run([sys.executable,str(p),str(hero/'licensed/shiba.glb'),str(tid),str(hero)],check=True)
 a=json.loads(tid.read_text());tid.unlink()
 for new in a['meshes']:
  idx=next(i for i,m in enumerate(d['meshes']) if m['id']==new['id']);d['meshes'][idx]=new
 for w in d['skin']:
  if w['mesh'] in a['weights']:w['weights']=a['weights'][w['mesh']]
 # Rotate the torso nearer broadside and keep the head interacting with the bowl rather
 # than staring at the camera. Hinge motion and jaw remain authored, not camera billboards.
 root=next(o for o in d['objects'] if o['id']=='hero-shiba');root['rotation']=A.rd(A.yaw(45),6)
 root['position'][0]-=.021;root['position'][2]-=.005;root['position'][1]+=.0164
 ts=[0,23,47,71,93,113,132,150];rot=[-39,-36,-22,14,43,58,52,26];ya=[-69,-68,-67,-62,-64,-66,-69,-63];tr=A.rotations(ts,lambda i,t:A.qmul(A.yaw(ya[i]),A.pitch(rot[i])))
 for w in d['skin']:
  if w['mesh'].startswith('hero-mint-shiba'):w['track']=tr
 for o in d['objects']:
  if o['id']=='hero-shiba-neck':o['animation']=tr
  if o['id']=='hero-shiba-mandible' or o['id'].startswith('hero-palate-'):
   aj=[-4,-6,-19,-53,-71,-69,-54,-22];part=1. if o['id']=='hero-shiba-mandible'else .25*int(o['id'][-1]);o['animation']=A.rotations(ts,lambda j,t:A.pitch(aj[j]*part))

 # A wide, slightly flared blue enamel bowl with a shallow dark inner water surface.
 bowl=next(o for o in d['objects'] if o['id']=='hero-glazed-bowl');bowl['size']=[.411,.291,.384]
 m=next(m for m in d['meshes'] if m['id']=='hero-bowl')
 raw=np.frombuffer(bytes.fromhex(m['v12']),np.uint8).copy().reshape(-1,12);p=raw[:,:6].copy().view('<i2').astype(float)/32767;rad=np.linalg.norm(p[:,[0,2]],axis=1);shade=(p[:,1]-p[:,1].min())/(np.ptp(p[:,1])+1e-9);old=raw[:,9:].copy()
 for i,(r,s,rgb) in enumerate(zip(rad,shade,old)):
  c=[40,139,227] if r>.66 else [69,155,225]
  if s>.83 and r>.69:c=[141,202,245]
  if r<.61 and s<.81:c=[55,123,180]
  raw[i,9:]=np.clip(np.array(c)*(.86+.16*s),0,255).astype(np.uint8)
 m['v12']=raw.tobytes().hex()
 for o in d['objects']:
  if o.get('mesh','').startswith('custom:hero-mint-shiba'):o.update(finish='matte',surface_roughness=.93)
 from dish import glazed,cheek
 glazed(d,A);cheek(d,A)
 from facepads import append
 append(d,a,A)

def silver(d):
  import runpy
  ss=json.loads((hero/'licensed/silver.json').read_text());mm=ss['kind']['head']
  d=runpy.run_path(str(hero/'trial-silver.py'))['swap'](d,ss)
  oo={k['id']:k for k in d['objects']};hood=oo['hero-reacher-head'];hood['rotation']=A.rd(A.qmul(A.yaw(-61),A.pitch(11)),6)
  # Rest of body remains on its original floor. The near/far paws target different points:
  # both rise beside the muzzle, then the nearer paw reaches the low cabinet control.
  ts=[0,17,35,56,76,94,117,135,150]
  for f,angles in [('hero-paw-2',[100,100,72,57,27,37,80,105,89]),('hero-paw-0',[94,91,67,81,34,43,83,105,97])]:
   q=oo[f];q['animation']=A.rotations(ts,lambda j,t:A.pitch(angles[j]))
  # The far hip counterbalances the reach; retain the existing asymmetric lift after midshot.
  kq=oo['hero-reacher']['animation']['keys'];dgr=[1,2,5,8,13,11,9,3,0]
  for i,k in enumerate(kq):k['rotation']=A.rd(A.qmul(k['rotation'],A.pitch(-dgr[i])),6)

  P,U,T,tx=glb('silvertabby');p=P[:,[2,1,0]].copy();p[:,2]*=-1;x,y,z=p[T].mean(1).T;head=y>.21-.21*(x-.24)
  # Reference is silvery, almost white. Preserve recessed eye, nostril and mouth detail
  # from the author's photographed face. Brighten only the coat; neutralize tabby hue.
  q=np.asarray(tx[0]).astype(float);L=q@np.array([.2126,.7152,.0722])
  dark=np.clip((90-L)/63,0,1)**2;g=(.32*L+156)*(1-dark)+L*dark
  tx[0]=Image.fromarray(np.stack([g-.8,g,g+1.3],2).clip(0,255).astype('uint8'))
  rec=maps('mint-silver-face',tx,112,'silver');d.setdefault('surface_maps',[]).append(rec)
  h,ln=source_tris(mm,head,p,T,U,np.array([.055,.051,.050]),True);restore(d,mm,h,ln,U,rec['id'],112)
  return d

def apply(n):
 scene=f'{n:02}.json';d=json.load(open(base/scene));size=176
 if n==4:
  shape_shiba(d)
  from tatami import adjust
  adjust(d)
  P,uv,t,tx=glb('shiba');p=P[:,[2,1,0]].copy();p[:,2]*=-1;x,y,z=p[t].mean(1).T;head=(x>.548-.46*(y-.16))&(y>.035)|(y>.51)&(x>.10);jaw=head&(x>.613)&(y<.326+.175*(x-.575))&(y>.245)
  # Agent-authored coat correction is written to the *original* animal UV islands.
  # It brightens hind feathering/toes and tail tip, leaving source hair albedo/pores intact.
  x0,y0,z0=p.T;sm=lambda t:(lambda u:u*u*(3-2*u))(np.clip(t,0,1))
  back=sm((-.20-x0)/.25)*sm((.02-y0)/.21)*sm((y0+.54)/.20)*sm((z0+.12)/.20)
  toes=sm((-.40-y0)/.30);tip=sm((y0-.43)/.20)*sm((-.52-x0)/.16)
  # The live near hock has a visible cream-to-ochre patch and bright cream pads.
  # Ellipsoidal feathering stays attached to the retargeted original body surface.
  haunch=np.exp(-1.35*((x0+.625)/.205)**2-1.42*((y0+.322)/.168)**2)*sm((z0+.03)/.17)
  pale=np.maximum.reduce([.54*back,.98*toes,.94*tip,.99*haunch])
  nsz=512;ms=Image.new('L',(nsz,nsz),0);dr=ImageDraw.Draw(ms)
  for raw in t:
   g=int(round(255*pale[raw].mean()))
   if g:dr.polygon([(int(u*nsz),int(v*nsz))for u,v in uv[raw]],g)
  q=np.asarray(tx[0].resize((nsz,nsz),Image.Resampling.LANCZOS)).astype(float);aa=(np.asarray(ms)/255)[:,:,None]
  lum=q@np.array([.21,.71,.08]);cre=np.array([247,238,219])[None,None,:]*(.91+.11*lum[:,:,None]/170.)
  # Pigmented guard hairs stay a copper brown in daylight, strong local chroma before
  # being illuminated. Cream Urajiro is anatomical (low jaw, rear sole and chest);
  # don't turn the entire near hip into a pale diffuse slab.
  Lq=q@np.array([.21,.72,.07]);chroma=q.max(2)-q.min(2)
  warm=sm((q[:,:,0]-q[:,:,2]-24)/47)*(1-sm((q[:,:,2]-124)/55))*sm((Lq-14)/45)
  stain=np.stack([q[:,:,0]*.94+5.,q[:,:,1]*.80+1.,q[:,:,2]*.65],2)
  q=q*(1.-warm[:,:,None])+stain*warm[:,:,None]
  q=q*(1-aa)+cre*aa
  # Natural gray/black muzzle and pigment around the near lips, brighter cranial orange:
  # individualized anatomical local contrast, preserving original UV-based fur variation.
  black=sm((x0-.582)/.115)*sm((y0-.21)/.085)*(1.-sm((y0-.360)/.126))*(.68+.28*sm((abs(z0)-.031)/.078))
  chin=sm((x0-.28)/.18)*(1.-sm((x0-.58)/.12))*sm((y0-.046)/.085)*(1.-sm((y0-.162)/.14))
  # The inside of triangular ears and diffuse cheek pads absorb more light than an all-white mask.
  ear=sm((y0-.684)/.132)*sm((abs(z0)-.060)/.12)*sm((x0-.447)/.111)
  # Rounded backward sweep of dark underfur around white cheek. The asymmetric
  # feathered ellipsoidal boundary avoids a square vertical beard under the jaw.
  rray=.223-.39*(x0-.457)+.053*sm((abs(z0)-.045)/.105)
  ruff=np.exp(-1.15*((x0-.488)/.207)**2-1.04*((y0-rray)/.163)**2)*sm((x0-.205)/.16)*sm((y0+.038)/.073)
  faceMask=np.maximum.reduce([.94*black,.80*chin,.85*ear,.87*ruff])
  bmask=Image.new('L',(nsz,nsz),0);brush=ImageDraw.Draw(bmask)
  for f in t:
   v=int(round(255*faceMask[f].mean()))
   if v:brush.polygon([(int(u*nsz),int(vv*nsz))for u,vv in uv[f]],v)
  gg=(np.asarray(bmask)/255.)[:,:,None];L=(q@np.array([.22,.67,.11]))[:,:,None];q=q*(1.-gg)+(np.array([20.,23.,29.])[None,None,:]+L*.17)*gg
  tx[0]=Image.fromarray(q.clip(0,255).astype('uint8'))
  rec=maps('mint-shiba-coat',tx,size,'shiba');d.setdefault('surface_maps',[]).append(rec)
  for part,mask,cell in [('body',~head,.052),('head',head&~jaw,.025),('jaw',jaw,.025)]:
   mid='hero-mint-shiba-'+part
   h,ln=source_tris(mid,mask,p,t,uv,cell,True);restore(d,mid,h,ln,uv,rec['id'],size)
 if n==1:
  P,uv,t,tx=glb('tabby');m='hero-ginger-cc0-curled'
  # Existing B16 used a denser, independently frozen simplification with no stored corner provenance.
  # Restore the equivalent same-scale earlier parent mesh whose source lineage is documented.
  src=json.loads((hero/'licensed/ginger.json').read_text());idx=next(i for i,z in enumerate(d['meshes']) if z['id']==m);d['meshes'][idx]=src['mesh']
  actor=next(o for o in d['objects'] if o.get('mesh')=='custom:'+m);actor['size']=[round(2*src['scale'],5)]*3
  h,ln=source_tris(m,np.ones(len(t),bool),P,t,uv,np.array([.076,.065,.073]),False);rec=maps('mint-ginger-coat',tx,size,'ginger');d.setdefault('surface_maps',[]).append(rec);restore(d,m,h,ln,uv,rec['id'],size);silver(d)
  from catpose import swap
  swap(d,A)
  from stripe import edit
  edit(d,A)
  from silvertorso import rebuild
  rebuild(d,A,glb)
  from forelimb import replace
  replace(d,A)
  from tailfit import swap as fit_tail
  fit_tail(d,A)
  for o in d['objects']:
   if o.get('mesh') in ('custom:hero-ginger-cc0-curled','custom:hero-cc0-silver-head'):o.update(finish='matte',surface_roughness=.92)

 if n==1:
  from reachneck import apply as stretchneck
  stretchneck(d,A)
 if n==4:
  from caninefit import fit as fit_mandible
  fit_mandible(d,A)
 from weld import optimize
 optimize(d)
 (out/scene).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':
 apply(4);apply(1)
