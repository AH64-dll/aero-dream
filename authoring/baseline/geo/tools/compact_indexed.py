"""Optional lossless packing step for editable Aero Dream scene assets.
Only exact encoded 12-byte vertex records within a single mesh may share an index.
Triangle sequence, authored seams, material, normals, color and skin/object boundaries never change.
"""
import argparse,json,struct
from pathlib import Path
def compact_mesh(m):
 if 'v12' not in m or 'i16' not in m or set(m)-{'id','v12','i16','sky8'}:return 0
 raw=bytes.fromhex(m['v12']);ix=bytes.fromhex(m['i16']);assert len(raw)%12==0 and len(ix)%6==0
 sky=bytes.fromhex(m['sky8'])if 'sky8' in m else b'';assert not sky or len(sky)*12==len(raw)
 remap=[];known={};out=bytearray();skyout=bytearray()
 for k in range(0,len(raw),12):
  vertex=raw[k:k+12];ambient=sky[k//12:k//12+1];key=(vertex,ambient);idx=known.get(key)
  if idx is None:idx=len(out)//12;out.extend(vertex);skyout.extend(ambient);known[key]=idx
  remap.append(idx)
 if len(out)==len(raw):return 0
 packed=bytearray(len(ix))
 for i,(a,)in enumerate(struct.iter_unpack('<H',ix)):
  b=remap[a];struct.pack_into('<H',packed,i*2,b)
  assert raw[a*12:a*12+12]==out[b*12:b*12+12]
 if sky:m['sky8']=skyout.hex()
 m['v12']=out.hex();m['i16']=packed.hex();return (len(raw)-len(out))//12
def compact(d):return sum(compact_mesh(m)for m in d.get('meshes',[]))
if __name__=='__main__':
 p=argparse.ArgumentParser(description=__doc__);p.add_argument('src',type=Path);p.add_argument('out',type=Path);a=p.parse_args();a.out.mkdir(parents=True,exist_ok=True)
 if a.src.resolve()==a.out.resolve():p.error('Use separate output directory')
 for f in sorted(a.src.glob('*.json')):
  d=json.loads(f.read_bytes());n=compact(d);(a.out/f.name).write_text(json.dumps(d,separators=(',',':'),allow_nan=False));print(f.name,'saved',n,'vertices;',n*48,'GPU bytes')
