"""Scene-ready projection-independent LOD from the publisher's CC0 static GLB. Sample real albedo, not reference footage."""
from geom49 import *
import numpy as np
from PIL import Image
from io import BytesIO
import hashlib
def convert(file):
 binary=Path(file).read_bytes();assert hashlib.sha256(binary).hexdigest()=='d2ab30e5a301a5bd56810809b3077215b14f9de7bf1f70cd6e9ae413e1202aaf';J=struct.unpack_from('<I',binary,12)[0];d=json.loads(binary[20:20+J]);buf=binary[28+J:]
 def view(i):
  v=d['bufferViews'][i];start=v.get('byteOffset',0);return buf[start:start+v['byteLength']]
 def acc(i): 
  a=d['accessors'][i];return np.frombuffer(view(a['bufferView']),dtype={5126:'<f4',5125:'<u4',5123:'<u2'}[a['componentType']],offset=a.get('byteOffset',0)).reshape(a['count'],-1)
 P=acc(0);N=acc(1);UV=acc(2);IX=acc(3).reshape(-1,3);IM=np.asarray(Image.open(BytesIO(view(d['images'][0]['bufferView']))).convert('RGB').resize((512,512),Image.Resampling.LANCZOS))
 C=IM[np.clip(np.round(UV[:,1]*511).astype(int),0,511),np.clip(np.round(UV[:,0]*511).astype(int),0,511)].astype(float)
 lo=P.min(0);hi=P.max(0);span=hi-lo; S=(P-lo)/span
 # Shared cell reduction across source UV seams with visually distinct normal domains left separate.
 for dims in ([13,18,39],[11,16,34],[10,15,31],[9,12,29]):
  key=np.floor(S*np.array(dims)+.5).astype(int);key=np.c_[key,(C.mean(1)>153).astype(int)]
  unique,inv=np.unique(key,axis=0,return_inverse=True)
  PS=np.stack([np.bincount(inv,weights=P[:,i])/np.bincount(inv) for i in range(3)],1);NS=np.stack([np.bincount(inv,weights=N[:,i])/np.bincount(inv)for i in range(3)],1);CS=np.stack([np.bincount(inv,weights=C[:,i])/np.bincount(inv)for i in range(3)],1)
  ids=inv[IX];ids=ids[(ids[:,0]!=ids[:,1])&(ids[:,0]!=ids[:,2])&(ids[:,1]!=ids[:,2])]
  _,uni=np.unique(np.sort(ids,axis=1),axis=0,return_index=True);ids=ids[np.sort(uni)]
  if len(PS)<5000 and len(ids)<7000:break
 PS-=.5*(hi+lo);PS/=span.max()*.5
 ns=np.linalg.norm(NS,axis=1);ns[ns<1e-5]=1;NS=NS/ns[:,None]
 fallback=(np.linalg.norm(NS,axis=1)<.5);NS[fallback]=[0,1,0]
 return pack_norm_mesh('licensed-marina-cruiser',PS.tolist(),NS.tolist(),CS.tolist(),ids.ravel().tolist())
def apply(b,mesh):
 mo=[o for o in b.d['objects']if o.get('instance')=='geo-showcase-yacht'];select(b,{'geo-showcase-yacht','geo-marina-flybridges'})
 b.d['meshes'].append(mesh);b.d['templates'].append(dict(id='geo-licensed-marina-cruiser',mesh='custom:licensed-marina-cruiser',material='pearl',finish='matte',tint_srgb=[250,251,250],surface_roughness=.43))
 for j,(uv,L,angle) in enumerate([((.288,.516),6.4,-.23),((.350,.529),6.42,-.60),((.408,.542),5.2,-.92)]):
  p=b.floor(*uv,.10);# center an actual hull near the waterline. Imported normalized height is ~42% of LOA.
  H=L*.418;wy=H*.42
  o=dict(id='anchored-harbor-cruiser-'+str(j),instance='geo-licensed-marina-cruiser',position=[p[0],wy,p[2]],size=[L,L,L],rotation=yaw(angle));b.d['objects'].append(o)
