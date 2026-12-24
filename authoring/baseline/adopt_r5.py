import json,sys
from pathlib import Path
D,Q=map(Path,sys.argv[1:])
for i in range(1,6):
 p=D/f'{i:02d}.json';d=json.loads(p.read_bytes());q=json.load(open(Q/p.name));a=d['environment']['atmosphere'];b=q['environment']['atmosphere'];day=d['lights']['daylight'];qday=q['lights']['daylight']
 for k in ['scatter_cell','air_scatter','sky_response','lens_response']:
  if k in b:a[k]=b[k]
 for k in ['extinction','haze','haze_start']:day[k]=qday[k]
 fs={1:[0,7,-49,140],4:[0,14,-60,190],5:[0,10,-68,240]}
 if i in fs:day['far_shadow']=fs[i]
 if i==5:
  # Side/front daylight exposes curved facades and produces genuine cast shadows
  # at both architecture scales; leave the foreground visibly under the nearest oak.
  d['lights']['sun_direction']=[-.72,-.57,-.28];d['lights']['sun_color']=[255,248,226]
  d['lights']['sun_intensity']=5.0;day['strength']=.96;day['haze_start']=36.;day['extinction']=.0044
  strip=dict(qday['strips'][-1]);strip.update(power=2.7,radius=.8,color=[1.,.9,.65],range=3.9);day['strips'].append(strip)
 p.write_text(json.dumps(d,separators=(',',':')))
