from geom49 import *
import argparse
ap=argparse.ArgumentParser();ap.add_argument('src',type=Path);ap.add_argument('out',type=Path);ap.add_argument('shots',nargs='*',type=int);a=ap.parse_args();a.out.mkdir(exist_ok=True,parents=True)
for i in a.shots or [1,2,3,4,5]:
 d=json.loads((a.src/f'0{i}.json').read_text());b=Builder(d);b.n=23000;op=globals().get(['','station','atrium','aquarium','roof','coast'][i])
 if op:
  op(b)
  from compact_indexed import compact
  used={o.get('instance')for o in d['objects']};d['templates']=[t for t in d['templates'] if t['id']in used];tm={t['id']:t.get('mesh')for t in d['templates']};asset={tm.get(o.get('instance'),o.get('mesh'))for o in d['objects']};d['meshes']=[m for m in d['meshes'] if 'custom:'+m['id']in asset];compact(d)
 (a.out/f'0{i}.json').write_text(json.dumps(d,separators=(',',':')));print(i,len(d['meshes']),len(d['objects']))
