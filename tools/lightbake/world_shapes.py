"""Immutable world triangles for portable light baking. Parent pose inherits translation/rotation, never size.
Only bind-space objects with static ancestry are admitted. Skins and wind motion do not cast stale shadows."""
import numpy as np
from scipy.spatial.transform import Rotation
from functools import lru_cache
def expand(m):
 if "v12" not in m:
  return np.asarray(m["positions"],float)*.5,np.asarray(m["normals"],float),np.asarray(m["indices"],dtype=np.int32).reshape(-1,3)
 v=np.frombuffer(bytes.fromhex(m['v12']),np.dtype([('p','<i2',(3,)),('n','i1',(3,)),('c','u1',(3,))]))
 return v['p']/65534.,v['n']/127.,np.frombuffer(bytes.fromhex(m['i16']),'<u2').reshape(-1,3)
def object_data(d):
 tm={v['id']:v for v in d.get('templates',[])}
 return [dict(tm.get(o.get('instance'),{}),**o) for o in d['objects']]
@lru_cache(maxsize=16)
def primitive(k):
 if k in ('box','cube'):
  p=[[a,b,c]for c in[-1,1]for b in[-1,1]for a in[-1,1]]
  ix=[[0,1,3],[0,3,2],[4,6,7],[4,7,5],[0,4,5],[0,5,1],[2,3,7],[2,7,6],[0,2,6],[0,6,4],[1,5,7],[1,7,3]]
 elif k=='bevel':
  p=[];ix=[];pts=[-1.,-.96,-.90,-.82,.82,.90,.96,1.]
  for face in range(6):
   base=len(p)
   for i,a in enumerate(pts):
    for j,b in enumerate(pts):
     v=np.array([(a,b,1),(-a,b,-1),(1,b,-a),(-1,b,a),(a,1,-b),(a,-1,b)][face]);c=v.clip(-.82,.82);p.append(c+.18*(v-c)/np.linalg.norm(v-c))
     e=base+i*8+j
     if i<7 and j<7:ix.extend(((e,e+8,e+1),(e+8,e+9,e+1)))
 elif k=='sphere':
  p=[[0,0,1]];ix=[]
  for j in range(32):ix.append([0,1+j,1+(j+1)%32])
  for i in range(15):
   t=np.pi*(i+1)/16
   for j in range(32):
    a=1+32*i;b=a+32;h=(j+1)%32;r=np.pi*j/16;p.append([np.sin(t)*np.cos(r),np.sin(t)*np.sin(r),np.cos(t)])
    if i<14:ix.extend(((a+j,b+h,a+h),(b+h,a+j,b+j)))
  p.append([0,0,-1])
  for j in range(32):ix.append([449+j,481,449+(j+1)%32])
 elif k=='ring':
  p=[];ix=[]
  for i in range(37):
   for j in range(11):
    a=i/36*2*np.pi;b=j/10*2*np.pi;r=.79+.21*np.cos(b);p.append([r*np.cos(a),r*np.sin(a),.21*np.sin(b)]);e=11*i+j
    if i<36 and j<10:ix.extend(((e,e+11,e+1),(e+11,e+12,e+1)))
 elif k=='spindle':
  p=[];ix=[];profile=[(-1,0),(-.8,.12),(-.23,.72),(.16,1),(.37,.98),(.70,.72),(.87,.44),(1,0)]
  for i,(h,r) in enumerate(profile):
   for j in range(33):
    a=j/32*2*np.pi;p.append([r*np.cos(a),h,r*np.sin(a)]);e=i*33+j
    if i+1<len(profile) and j<32:
     if r>0:ix.append((e,e+33,e+1))
     if profile[i+1][1]>0:ix.append((e+1,e+33,e+34))
 else:return None
 return np.asarray(p)*.5,None,np.asarray(ix,dtype=np.int32)
def shapes(d):
 rows=object_data(d);by_id={o['id']:o for o in rows};cache={};data={m['id']:expand(m)for m in d.get('meshes',[])}
 skins={r['mesh'] for r in d.get('skin',[])}
 def pose(o,anc=()):
  ident=o['id']
  if ident in cache:return cache[ident]
  if ident in anc or len(anc)>=32:raise ValueError("invalid scene ancestry")
  r=Rotation.from_quat(o.get('rotation',[0,0,0,1]));p=np.asarray(o['position']);moving='animation'in o or 'track'in o
  if 'parent'in o:
   pp,rr,mm=pose(by_id[o['parent']],anc+(ident,));p=pp+rr.apply(p);r=rr*r;moving|=mm
  cache[ident]=(p,r,moving);return cache[ident]
 for o in rows:
  p,r,moving=pose(o);k=o.get('mesh','');f=o.get('finish','matte');tag=k.removeprefix('custom:')
  if moving or tag in skins or 'glass'in f or f in ('glow','caustic','wind-blades'):continue
  geo=data.get(tag)if k.startswith('custom:')else primitive(k)
  if geo is None:continue
  pt,n,ix=geo;s=np.asarray(o['size']);P=r.apply(pt*s)+p
  yield o,tag,P,ix,(r.apply(n/s)if n is not None else None)
