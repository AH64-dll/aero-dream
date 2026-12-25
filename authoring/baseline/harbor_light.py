"""Boat- and town-facing solar lighting, keeping the tree-covered hill in physically motivated shade."""
from pathlib import Path
import sys,json
def opt(d,mode):
 day=d['lights']['daylight'];L=d['lights']
 # The foreground is protected by an oak over eight metres across. The previous patch used
 # an unoccluded fixture above the path, so the entire path + seat glowed. Natural sunlight
 # and oak-shadow determine pool outline; no bright tube is exposed under the entire hedge.
 day['strips']=[s for s in day['strips'] if not(1.0<s.get('power',0)<35 and abs(s['a'][0]+.12)<.05 and abs(s['a'][1]-7.82)<.1)]
 if mode=='marine':d['environment']['atmosphere']['water_spectrum']='marine'
 if mode=='cross':L['sun_direction']=[-.53,-.41,.44];L['sun_intensity']=4.45
 if mode=='turned':L['sun_direction']=[.43,-.50,-.39];L['sun_intensity']=4.70
 # Cull broad diffuse fills that unintentionally expose the covered path; leave targeted catch in
 # the near crown, light on natural flowers. Only lift a tight oval in the clearing beyond the bench.
 L['local_lights']=[q for q in L.get('local_lights',[]) if abs(q['position'][0]-1.325077)>.06]
 if mode=='patch' and len(day['strips'])<8:
  day['strips'].append(dict(a=[1.60,7.68,-2.30],b=[2.06,7.69,-2.38],color=[1.,.91,.68],radius=.26,power=6.3,range=1.52,facing=[0.,-1.,0.]))
 return d
if __name__=='__main__':
 a,b=map(Path,sys.argv[1:3]);b.write_text(json.dumps(opt(json.loads(a.read_bytes()),sys.argv[3]),separators=(',',':')))
