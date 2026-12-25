"""Produce a native-3D shot sequence from 300 Aero frames; no reference media is a render input.
For final enable --hd to render at actual 1080² (never upscale).
"""
import argparse,concurrent.futures,json,os,subprocess,sys
from pathlib import Path
H=Path(__file__).resolve().parent
def main():
 a=argparse.ArgumentParser(description=__doc__);a.add_argument('engine',type=Path);a.add_argument('scenes',type=Path);a.add_argument('dir',type=Path);a.add_argument('--hd',action='store_true');a.add_argument('--workers',type=int,default=2,choices=(1,2,3));a.add_argument('--sound',type=Path)
 z=a.parse_args();D=z.dir.resolve();D.mkdir(parents=True,exist_ok=True)
 def work(n):
  log=D/('render-%d.log'%n)
  with log.open('w')as f:
   subprocess.run([sys.executable,str(H/'capture.py'),str(z.engine.resolve()),str(z.scenes.resolve()),str(D),'--shots',str(n),'--frames','all']+(['--hd']if z.hd else[]),stdout=f,stderr=subprocess.STDOUT,check=True)
  print('rendered native shot',n,flush=True)
 with concurrent.futures.ThreadPoolExecutor(z.workers)as ex:list(ex.map(work,range(1,6)))
 # ffmpeg sole input is the chronological real engine frames; valid receipts accompany each.
 cmd=['ffmpeg','-v','error','-n','-f','image2pipe','-vcodec','ppm','-framerate','24','-i','-']
 if z.sound:cmd+=['-i',str(z.sound.resolve()),'-map','0:v','-map','1:a:0','-c:a','aac','-b:a','192k']
 else:cmd+=['-an']
 cmd+=['-c:v','libx264','-crf','15','-preset','medium','-threads','2','-pix_fmt','yuv420p','-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709','-movflags','+faststart',str(D/'Aero-Dream-Five-Shots.mp4')]
 with subprocess.Popen(cmd,stdin=subprocess.PIPE)as enc:
  try:
   for n in range(1,6):
    rec=[json.loads(rx)for rx in(D/('receipts-%02d.jsonl'%n)).read_text().splitlines()];assert len(rec)==60 and [r['frame']for r in rec]==list(range(60)) and all(r['studio']['origin']=='offscreen'for r in rec)
    for i in range(60):enc.stdin.write((D/('s%02d-f%02d.ppm'%(n,i))).read_bytes())
  finally:enc.stdin.close()
  assert enc.wait()==0
 subprocess.run(['ffprobe','-v','error','-show_entries','stream=codec_name,width,height,nb_frames,r_frame_rate,duration','-of','json',str(D/'Aero-Dream-Five-Shots.mp4')],check=True)
if __name__=='__main__':main()
