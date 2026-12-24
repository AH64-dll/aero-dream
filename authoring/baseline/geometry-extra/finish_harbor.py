from geom49 import *
import v51hybrid,cove53,yacht_import
from copy import deepcopy
def apply(src,out):
 d=json.loads(Path(src).read_bytes());b=Builder(d);b.n=28000;v51hybrid.main(b)
 temp=Builder(json.loads(Path(src).read_bytes()));temp.n=28000;cove53.fresh(temp)
 extras={'lavender-linear-diffusers','glazed-linear-light-troughs','marina-distant-crowns','turquoise-marina-woodland'};replace={'pearl-lamp-lenses','porcelain-lamp-bezels','turquoise-marina-woodland'}
 for m in temp.d['meshes']:
  if m['id']in replace:b.d['meshes']=[m0 for m0 in b.d['meshes']if m0['id']!=m['id']]+[m]
  elif m['id']in extras:b.d['meshes'].append(m)
 for t in temp.d['templates']:
  if t.get('mesh','').removeprefix('custom:') in extras and not any(k['id']==t['id']for k in b.d['templates']):b.d['templates'].append(t)
 sel={t['id']for t in b.d['templates']if t.get('mesh','').removeprefix('custom:') in extras}
 select(b,sel|{'geo-sphere-mint-glow'})
 for o in temp.d['objects']:
  if o.get('instance')in sel:
   oo=deepcopy(o);oo['id']='b18-'+o['id'];b.d['objects'].append(oo)
 # Extend only the back part of the existing blue tank. Keeping the original curvature, smooth
 # normals and vertex colours ensures there is no straight seam down the back of the enclosure.
 name='continuous-azure-tank';m=next(m for m in b.d['meshes']if m['id']==name);o=next(o for o in b.d['objects']if o.get('instance')=='geo-'+name);V=list(struct.iter_unpack('<3h3b3B',bytes.fromhex(m['v12'])));work=Mesh()
 for v in V:
  x,y,z=[o['position'][i]+v[i]*o['size'][i]/65534 for i in range(3)]
  if z< -14.5 and x<4.55:x-=1.75*clamp((4.55-x)/1.31)
  work.v((x,y,z),tuple(n/127 for n in v[3:6]),v[6:9])
 work.ix=[k[0]for k in struct.iter_unpack('<H',bytes.fromhex(m['i16']))];mesh,c,r=work.asset(name);m.update(mesh);o['position']=rounded(c);o['size']=[round(2*r,6)]*3
 yacht_import.apply(b,json.loads((Path(__file__).parent/'yacht/marina-lod.json').read_bytes()))
 used={o.get('instance')for o in b.d['objects']};b.d['templates']=[t for t in b.d['templates']if t['id']in used];tm={t['id']:t.get('mesh')for t in b.d['templates']};active={tm.get(o.get('instance'),o.get('mesh')) for o in b.d['objects']};b.d['meshes']=[m for m in b.d['meshes']if 'custom:'+m['id']in active]
 Path(out).write_text(json.dumps(b.d,separators=(',',':')))
if __name__=='__main__':apply(sys.argv[1],sys.argv[2])
