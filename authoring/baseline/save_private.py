from pathlib import Path
import zipfile,sys,hashlib,json,datetime,shutil
w=Path(sys.argv[1]);tag=sys.argv[2];frozen=sys.argv[3] if len(sys.argv)>3 else 'freeze-r1';captures=sys.argv[4] if len(sys.argv)>4 else 'capture-freeze1';src=w/'working';out=w/('Aero-Dream-Internal-'+tag+'-Recovery.zip')
report={'status':'engineering checkpoint only; visual gate pending or failed, not a final video','source':'Linux Rust-compatibility projection; no claim of native Rattle, Windows, or physical GPU validation. Original reference excluded.','baseline':'B16','work':'opt-in material maps, physical lenses/sky, reflected retail lighting, water/underwater light transport, cooked scene geometry and actor assets. Checkpoint is editable; unfinished details remain. All render captures originate from real GL engine.','film':'12.5 sec, 24fps, original five-location reference is assessment only. Do not substitute borrowed frames.'}
(src/'INTERNAL-STATUS.json').write_text(json.dumps(report,indent=2)+'\n')
fresh=lambda p: not any(x in ('target','__pycache__','.git') for x in p.parts) and p.suffix not in ('.pyc','.ppm','.mp4') and p.name!='SHA256SUMS'
with zipfile.ZipFile(out,'w',zipfile.ZIP_DEFLATED,compresslevel=6) as z:
 rows={}
 def add(f,n):
  z.write(f,n);rows[n]=hashlib.sha256(f.read_bytes()).hexdigest()
 for f in sorted(src.rglob('*')):
  if f.is_file() and fresh(f):add(f,str(Path('Aero-Dream-Workprint')/f.relative_to(src)))
 for f in sorted((w/'author').rglob('*')):
  if 'skies' in f.relative_to(w/'author').parts:continue
  if f.is_file() and fresh(f):add(f,str(Path('production-helpers')/f.relative_to(w/'author')))
 for f in sorted((w/frozen).glob('walk-*.log')):
  if f.stat().st_size:add(f,'private-qa/'+f.name)
 for f in sorted((w/captures).glob('receipts-*.jsonl')):
  if f.stat().st_size:add(f,'private-qa/'+f.name)
 z.writestr('CONTENTS.sha256',''.join(f'{v}  {k}\n' for k,v in sorted(rows.items())))
with zipfile.ZipFile(out)as z:assert z.testzip() is None
print(out.stat().st_size,hashlib.sha256(out.read_bytes()).hexdigest(),out)
