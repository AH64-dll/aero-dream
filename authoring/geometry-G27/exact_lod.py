"""Combine *identical* packed vertices on static authored geometry; positions/colours/normals/UV/shadow all in the identity key."""
from geom49 import *
def do(d):
 for m in d['meshes']:
  if 'v12'not in m:continue
  # The older water/actor testcases use vertex offsets to animate selected basins; never remap those.
  if not(m['id'].startswith('sunroom-') or m['id']in ['atr-leaves','flower-islets','shaped-bonsai-trees','trained-pine-boughs','niwaki-needle-spray','niwaki-whorl','levitating-terrace']):continue
  vs=bytes.fromhex(m['v12']);uu=bytes.fromhex(m.get('uv16',''));ao=bytes.fromhex(m.get('sky8',''));ns=[];ps=bytearray();us=bytearray();sk=bytearray();seen={};ix=struct.unpack('<%dH'%(len(m['i16'])//4),bytes.fromhex(m['i16']))
  for ii in ix:
   v=vs[ii*12:(ii+1)*12];t=uu[ii*4:(ii+1)*4];s=ao[ii:ii+1];key=v+t+s
   if key not in seen:seen[key]=len(seen);ps+=v;us+=t;sk+=s
   ns.append(seen[key])
  m['v12']=ps.hex();m['i16']=struct.pack('<%dH'%len(ns),*ns).hex()
  if us:m['uv16']=us.hex()
  if sk:m['sky8']=sk.hex()
def apply(src,out):
 d=json.load(open(src));do(d);Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
