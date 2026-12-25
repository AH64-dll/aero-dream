"""Exact-attribute indexing. Preserve position, normal, vertex color, UV, sky transmission,
all skin fields and all triangle order. Applied only when geometry > 2MiB. No lossy LOD."""
import numpy as np
def optimize(d):
 def budget(m):
  return (len(m['v12'])//24*(52 if m.get('surface_map')else 48)+len(m['i16']) if 'v12'in m else len(m['positions'])*(52 if m.get('surface_map')else 48)+len(m['indices'])*4)
 total=sum(budget(m)for m in d['meshes'])
 for m in sorted(d['meshes'],key=budget,reverse=True):
  if total<=2030000:break
  if 'v12'not in m:continue
  n=len(m['v12'])//24
  channels=[(m,k,col)for k,col in [('v12',12),('uv16',4),('sky8',1)] if k in m]+[(w,'weights',1)for w in d.get('skin',[])if w['mesh']==m['id']]
  attr=np.concatenate([np.frombuffer(bytes.fromhex(row[k]),np.uint8).reshape(n,col)for row,k,col in channels],axis=1)
  ix=np.frombuffer(bytes.fromhex(m['i16']),'<u2');use,loc=np.unique(ix,return_inverse=True)
  _,idx,iv=np.unique(attr[use],axis=0,return_index=True,return_inverse=True);saved=(n-len(idx))*(52 if 'surface_map'in m else 48)
  if saved<=0:continue
  st=0
  for row,k,col in channels:row[k]=attr[use[idx],st:st+col].copy().tobytes().hex();st+=col
  m['i16']=iv[loc].astype('<u2').tobytes().hex();total-=saved
  print('exact weld',m['id'],'saved bytes',saved,'remaining',total)
 return d
