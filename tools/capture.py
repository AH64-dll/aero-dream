"""Capture real frames through the engine's authoring-host protocol; see CLI help."""
from pathlib import Path
import argparse,json,os,subprocess,tempfile,hashlib,time,sys
H=Path(__file__).resolve().parent; B=H.parent
def main():
 ap=argparse.ArgumentParser(description=__doc__);ap.add_argument('engine',type=Path);ap.add_argument('scenes',type=Path);ap.add_argument('out',type=Path);ap.add_argument('--shots',default='1,2,3,4,5');ap.add_argument('--frames',default='31');ap.add_argument('--hd',action='store_true');ap.add_argument('--catalog',type=Path,default=B/'scenes/water-study.aero');ap.add_argument('--reduced',action='store_true')
 a=ap.parse_args();frames=list(range(60))if a.frames=='all'else list(map(int,a.frames.split(',')));shots=list(map(int,a.shots.split(',')));sz=1080 if a.hd else 568;out=a.out.resolve();out.mkdir(parents=True,exist_ok=True)
 env=dict(os.environ,AERO_SQUARE_STUDIO='1',AERO_EGL='surfaceless',LIBGL_ALWAYS_SOFTWARE='1',LP_NUM_THREADS='2')
 if a.hd:env['AERO_STUDY_RESOLUTION']='1080'
 else:env.pop('AERO_STUDY_RESOLUTION',None)
 for shot in shots:
  doc=json.loads((a.scenes/('%02d.json'%shot)).read_text());scenebytes=json.dumps(doc,separators=(',',':'),allow_nan=False).encode();dhash=hashlib.sha256(scenebytes).hexdigest();head=('P6\n%d %d\n255\n'%(sz,sz)).encode()
  with tempfile.TemporaryDirectory(prefix='aero-fidelity-')as temp, (out/('studio-%02d.log'%shot)).open('ab')as log,subprocess.Popen([str(a.engine.resolve()),'--scene',temp,'--catalog',str(a.catalog.resolve())],env=env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=log)as c, (out/('receipts-%02d.jsonl'%shot)).open('a')as receipt:
   rev=1
   try:
    for f in frames:
     t=round(f*60/24);msg=b'{"op":"preview","base":%d,"tick":%d,"reduced":%s,"document":'%(rev,t,b'true'if a.reduced else b'false')+scenebytes+b'}\n';start=time.monotonic();c.stdin.write(msg);c.stdin.flush();line=c.stdout.readline(12*1024*1024)
     if not line:raise ValueError('No Studio response, check log')
     r=json.loads(line);del line
     if not r.get('ok'):raise ValueError((shot,f,r))
     rev=r['revision'];row=r['result'];raw=bytes.fromhex(row.pop('ppm_hex'))
     if row.get('origin')!='offscreen' or not raw.startswith(head) or len(raw)!=len(head)+sz*sz*3:raise ValueError('not a complete native offscreen frame')
     p=out/('s%02d-f%02d.ppm'%(shot,f));p.write_bytes(raw)
     receipt.write(json.dumps(dict(shot=shot,frame=f,tick=t,scene_sha256=dhash,ppm_sha256=hashlib.sha256(raw).hexdigest(),seconds=round(time.monotonic()-start,3),studio=row))+'\n');receipt.flush()
    print('captured',shot,len(frames),'frames',flush=True)
   finally:c.stdin.close()
if __name__=='__main__':main()
