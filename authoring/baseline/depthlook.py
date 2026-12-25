"""World-scale calibrated direct/ambient scattering, light-to-dark layers, and near meadow illumination."""
from pathlib import Path
import sys,json,math
p=Path(sys.argv[1])
settings={1:([.61,.32,.50],.019,10.0,[.54,.67,.79]),2:([.83,.38,.55],.036,8.0,[.69,.72,.85]),3:([.55,.26,.42],.012,9.5,[.50,.69,.78]),4:([.80,.32,.64],.026,8.8,[.68,.78,.92]),5:([.68,.32,.52],.012,22.0,[.50,.62,.78])}
for i,(sca,ext,start,col)in settings.items():
 f=p/f'{i:02d}.json';d=json.loads(f.read_bytes());L=d['lights'];D=L['daylight'];A=d['environment']['atmosphere'];A['air_scatter']=sca;D.update(extinction=ext,haze_start=start,haze=col)
 if i==5:
  # An opening in the old tree lets a warm patch land on the remote bend. Model its actual
  # world-space ground skylight; retain the surrounding fully shaded, cooler foreground.
  mid=[1.33,7.82,-1.71];R=D['strips']
  if len(R)<8:R.append(dict(a=[mid[0]-1.45,mid[1],mid[2]-.13],b=[mid[0]+1.55,mid[1]+.11,mid[2]+.19],color=[1.,.89,.72],radius=.97,power=30.,range=4.15,facing=[0.,-1.,0.]))
  # Maintain a readable natural shadow on the near side; do not globally brighten the lawn.
  L['sun_color']=[255,248,224];D['strength']=.96
 f.write_text(json.dumps(d,separators=(',',':')))
