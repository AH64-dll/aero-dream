"""Non-clobber recipes: source/dest directories containing 0N.json. Keeps art, actors, meshes, UVs and unrelated lighting fields intact."""
import json,copy
from pathlib import Path
HERE=Path(__file__).resolve().parent
def apply(s,i):
 p=HERE/'profiles.json'; cfg=json.loads(p.read_text()).get(str(i),{});a=s['environment']['atmosphere'];L=s['lights'];D=L['daylight'];T={t['id']:t for t in s['templates']}
 # Preserve all geometry authors' keys and additional actor/content; named optical
 # profile knows nothing about IDs of newly added meshes or animated subjects.
 for k,v in cfg.get('air',{}).items():a[k]=v
 for k,v in cfg.get('lights',{}).items():L[k]=v
 for k,v in cfg.get('day',{}).items():D[k]=v
 for k,row in cfg.get('templates',{}).items():
  if k in T:T[k].update(row)
 # Append each validated local fixture only once; do not displace newer authoring
 # if the eight-light budget is already full.
 for strip in cfg.get('extra_strips',[]):
  existing=D.setdefault('strips',[])
  if strip not in existing and len(existing)<8:existing.append(strip)
 if i==3:
  from exhibit_mount import apply as mount
  mount(s)
 return s
if __name__=='__main__':
 import argparse
 ap=argparse.ArgumentParser();ap.add_argument('source',type=Path);ap.add_argument('destination',type=Path);ap.add_argument('--shots',default='1,2,3,4,5');arg=ap.parse_args();arg.destination.mkdir(exist_ok=True,parents=True)
 for i in map(int,arg.shots.split(',')):
  name=f'{i:02d}.json';s=json.loads((arg.source/name).read_text());(arg.destination/name).write_text(json.dumps(apply(s,i),separators=(',',':'),allow_nan=False))
