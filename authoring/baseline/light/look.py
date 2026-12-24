"""Apply authored scene light profiles. May be applied to current art docs (never replaces meshes)."""
import json
from pathlib import Path
def apply(s,i):
 L=s['lights'];D=L['daylight'];A=s['environment']['atmosphere'];ts={t['id']:t for t in s['templates']}
 if i==2:
  A['water_spectrum']='diffuse-pond'
  # Dull chrome on the pod's sides reads opaque at normal incidence; use clear lacquered sills.
  for k,props in {'geo-sapphire-sides':dict(finish='pearlescent',surface_roughness=.32,tint_srgb=[176,195,203]),'geo-bullnose-bridge':dict(surface_roughness=.37,tint_srgb=[198,204,222]),'geo-sapphire-shell':dict(tint_srgb=[172,198,211],surface_roughness=.27)}.items():
   if k in ts:ts[k].update(props)
  # Warm finite sources make visible interior pockets against the cool shopping court.
  for a,b,c in [([5.2,6.5,-20.5],[9.6,6.5,-17.1],[1.,.62,.33]),([-11.2,6.6,-15.4],[-14.4,6.6,-11.5],[1.,.72,.43])]:
   if len(D['strips'])<8:D['strips'].append(dict(a=a,b=b,color=c,radius=.93,power=9.0,range=6.0))
 if i==3:
  for k,props in {'geo-ceiling-well':dict(finish='pearlescent',tint_srgb=[143,186,182],surface_roughness=.24),'geo-moulded-portal':dict(tint_srgb=[204,207,226],surface_roughness=.39),'geo-gallery-cove':dict(tint_srgb=[200,214,226],surface_roughness=.37),'geo-polished-porcelain':dict(finish='pearlescent',tint_srgb=[197,194,229],surface_roughness=.36)}.items():
   if k in ts:ts[k].update(props)
  for a,b,c,r,p,ran in [([-2.1,4.18,3.2],[-2.30,4.38,-9.7],[.83,.78,1.],.95,5.4,3.1),([2.7,4.1,3.6],[2.7,4.1,-8.7],[.39,.92,.89],1.45,7.8,4.9)]:
   if len(D['strips'])<8:D['strips'].append(dict(a=a,b=b,color=c,radius=r,power=p,range=ran,facing=[0.,1.,0.]))
 return s
if __name__=='__main__':
 import sys
 a,b=map(Path,sys.argv[1:3]);b.mkdir(exist_ok=True,parents=True)
 for i in (2,3):
  p=a/f'{i:02d}.json';(b/p.name).write_text(json.dumps(apply(json.loads(p.read_text()),i),separators=(',',':')))
