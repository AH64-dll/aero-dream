"""Localized acquisition: soft marine cove finish and actual twin luminaire beams.
Only named gallery geometry and its known local cove lights, never exposure, sky or the exhibit lights."""
from pathlib import Path
import sys,json,struct
def apply(d,mode='both'):
 t={i['id']:i for i in d['templates']};ms={x['id']:x for x in d['meshes']}
 if 'geo-gallery-cove'not in t:return d
 def sat(x):return max(0.,min(1.,x))
 if mode in ('finish','both'):
  for n,gain in [('gallery-cove',[.58,.69,.78]),('glazed-linear-light-troughs',[.74,.77,.86])]:
   m=ms[n];o=next(o for o in d['objects'] if o.get('instance')=='geo-'+n);v=bytearray.fromhex(m['v12'])
   for j in range(0,len(v),12):
    y=struct.unpack_from('<h',v,j+2)[0]*o['size'][1]/65534+o['position'][1]
    k=sat((y-3.1)/1.5);k=k*k*(3.-2.*k)
    for i in range(3):v[j+9+i]=round(v[j+9+i]*(1.+k*(gain[i]-1.)))
   m['v12']=v.hex()
  t['geo-ceiling-well'].update(tint_srgb=[149,208,212],surface_roughness=.53)
 if mode in ('lamp','both'):
  strips=d['lights']['daylight']['strips']
  for spot in strips:
   # The real downlights remain mounted and visible. Two broad uplights elsewhere
   # had former power equivalent to several extra lighting rows at the ceiling.
   a=spot['a'];b=spot['b']
   if a==[-.85,3.58,3.3]and b==[-.85,3.58,-11.2]:
    spot.update(power=2.55,color=[.65,.94,.90],radius=1.15)
   elif a==[-2.1,4.18,3.2]and abs(b[2]+9.7)<.01:
    spot.update(power=1.08,radius=1.0,color=[.81,.77,1.])
   elif 'facing'in spot and spot['facing']==[0.,-1.,0.] and 4.80<a[1]<4.84 and 4.80<b[1]<4.84:
    spot.update(power=2.55,color=[.90,.80,1.],radius=.57)
 return d
if __name__=='__main__':
 f,of=sys.argv[1:3];Path(of).write_text(json.dumps(apply(json.load(open(f)),sys.argv[3] if len(sys.argv)>3 else 'both'),separators=(',',':')))
