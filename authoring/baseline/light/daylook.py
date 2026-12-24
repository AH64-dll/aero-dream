"""Opt-in light/material recipes for latest 01..05 Five Places scenes; engine remains unchanged elsewhere."""
import json,sys
from pathlib import Path
def apply(s,i):
 k={t['id']:t for t in s['templates']}; L=s['lights'];D=L['daylight'];A=s['environment']['atmosphere']
 if i==1:
  # Outer bank is the daylight key; direct side light shapes the fork's gradient and
  # canopy glazing occludes it. Ground bounce should be soft warm green, not blue-gray.
  L.update(sun_direction=[.53,-.79,-.31],sun_color=[255,249,246],sun_intensity=5.1,ambient_intensity=.34)
  D.update(ground=[.54,.73,.45],glazing_through=.48,softness=.24)
  for n in ('geo-station-cast-fork','geo-station-bow','ceramic-y-column-matte'):
   if n in k:k[n].update(tint_srgb=[222,226,227],surface_roughness=.29)
 if i==4:
  L.update(sun_direction=[-.52,-.78,-.31],sun_color=[255,249,239],sun_intensity=6.5,ambient_color=[165,185,222],ambient_intensity=.43)
  D.update(strength=.96,softness=.22,ground=[.52,.62,.58])
  for n in ('geo-pool-ceramic-lip','geo-garden-bridge','geo-streamline-pavilion'):
   if n in k:k[n].update(tint_srgb=[249,244,243],surface_roughness=.26)
 if i==5:
  # Light enters from the right, passing the actual canopy before reaching the uphill trail.
  L.update(sun_direction=[-.73,-.66,.18],sun_color=[255,246,225],sun_intensity=6.1,ambient_color=[171,195,231],ambient_intensity=.44)
  D.update(ground=[.42,.61,.37],softness=.32,strength=.95)
 return s
if __name__=='__main__':
 a,b=map(Path,sys.argv[1:3]);b.mkdir(exist_ok=True,parents=True)
 for i in (1,4,5):
  p=a/f'{i:02d}.json';(b/p.name).write_text(json.dumps(apply(json.loads(p.read_text()),i),separators=(',',':')))
