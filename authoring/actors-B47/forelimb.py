"""Editable continuous shoulder, wrist and forepaw volume; analytic 2-bone targets, soft elbow skin.
The forelimb uses the existing actual bone orientations. The medial arm extends into torso, so
moving the upper arm cannot pull a detached rigid ball joint out of the shoulder."""
import numpy as np
def replace(d,A):
 sc=A.Scene(d);objs={o['id']:o for o in d['objects']}
 for j in [0,2]:
  upper=objs[f'hero-paw-{j}'];lower=objs[f'hero-forefinger-{j}'];mid=f'hero-stretch-forearm-{j}';a1=lower['position'][0];a2=.201;tip=a1+a2;N=7
  # Long scapular wrap blends into chest. Upper shoulder width tapers gradually into the
  # olecranon before the wider wrist and gently flattened toe.
  rows=[(-.048,-.003,0,.018,.021),(-.025,-.002,0,.039,.037),(.012,.001,0,.043,.039),(.106,.002,0,.033,.027),(.139,.001,0,.031,.024),(.162,0,0,.028,.024),(.187,0,0,.026,.024),(.232,.001,0,.024,.021),(.290,.002,0,.020,.019),(.319,.002,0,.024,.024),(.344,.001,0,.025,.024),(tip-.006,0,0,.017,.020),(tip,0,0,.004,.008)]
  # Match body diffuse in proximal ring, then short white guard hairs on foreleg, cream distal toe.
  def col(p,t,u,v):
   f=np.clip((p[0]+.02)/.30,0,1);side=np.clip(.51+.24*u+.135*v,0,1);l=(181.+23*f)+22.*side+11.*np.exp(-((p[0]-.32)/.052)**2)
   return (round(l+.15*f),round(l+1),round(l+2-1.5*f))
  m=A.Mesh();m.tube(rows,col,N);m.bounds_radius=.49;sc.mesh(mid,m);scale=sc.scale[mid]
  upper.update(mesh='custom:'+mid,size=A.rd([2*scale]*3),finish='matte',surface_roughness=.91)
  # Weight transition spans both segments. f-smooth joint produces one curvature, without
  # rigid tubes passing through one another. Fully weighted pads preserve exact hand goals.
  x=np.array(m.p)[:,0];u=np.clip((x-.100)/.117,0,1);w=u*u*(3.-2*u);d['skin'].append(dict(mesh=mid,pivot=A.rd([a1/scale,0,0]),track=lower['animation'],weights=np.rint(255*w).astype(np.uint8).tobytes().hex()))
 d['objects']=[o for o in d['objects']if o['id']not in ['hero-forefinger-0','hero-forefinger-2']]
 d['meshes']=[m for m in d['meshes']if m['id']not in ['hero-cat-glove','hero-cat-shoulder']]
 A.compact(d)
