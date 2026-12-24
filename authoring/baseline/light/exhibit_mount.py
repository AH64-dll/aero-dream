"""Place old exhibit fill on ceiling of the aquarium, not inside dolphins' path. Only touches exact old authored fixture."""
from pathlib import Path
import json
def apply(s):
 for t in s.get('lights',{}).get('daylight',{}).get('strips',[]):
  if t.get('a')==[4.15,2.13,-14.4] and t.get('b')==[4.62,1.92,-7.7]:
   t.update(a=[4.15,5.14,-14.4],b=[4.62,5.14,-7.7],radius=.76,power=3.80,range=4.8,color=[.48,.83,1.],facing=[0.,-1.,0.])
 return s
if __name__=='__main__':
 import sys
 for f in sys.argv[1:]:
  f=Path(f); f.write_text(json.dumps(apply(json.loads(f.read_text())),separators=(',',':')))
