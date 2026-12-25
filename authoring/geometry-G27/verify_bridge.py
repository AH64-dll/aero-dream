"""Exercise the real engine's footprint collision on the outward, return and water-edge paths."""
from pathlib import Path
import hashlib,json,math,subprocess,sys,os
dest,exe,cat=map(lambda s:Path(s).resolve(),sys.argv[1:4])
ops=[list(map(int,l.split()))for l in (dest/'walk-across.input').read_text().splitlines()[1:]]
def write(name,rows):(dest/name).write_text('aero-explore-input 1\n'+'\n'.join(' '.join(str(x)for x in row)for row in rows)+'\n')
write('walk-return.input',ops+[[n,-f,-s,-t,-p]for n,f,s,t,p in reversed(ops)])
# First forty percent of the same ground path is mid-span, not a sea wall. This attempts to walk off the side.
n=round(sum(row[0]for row in ops)*.48);l=[]
for row in ops:
 q=min(row[0],n)
 if q>0:l.append([q,*row[1:]])
 n-=q
write('walk-offside.input',l+[[180,0,1,0,0]])
env=dict(os.environ,SDL_VIDEODRIVER='dummy',AERO_EGL='surfaceless',LIBGL_ALWAYS_SOFTWARE='1',LP_NUM_THREADS='2')
res={}
for name in ['across','return','offside']:
 cmd=[str(exe),'--explore',str(dest/'02.json'),'--walk',str(dest/'02.walk'),'--catalog',str(cat),'--replay',str(dest/('walk-'+name+'.input'))]
 if name=='across'and not (dest/'physical-doorway.ppm').exists():cmd+=['--size','240','--capture',str(dest/'physical-doorway.ppm')]
 row=json.loads(subprocess.check_output(cmd,env=env).decode());res[name]=row;print(name,row,flush=True)
 assert row['grounded'] and row['scene_sha256']==hashlib.sha256((dest/'02.json').read_bytes()).hexdigest()
assert res['across']['blocked_ticks']==0 and abs(res['across']['feet'][1]-.6975)<.012
assert res['return']['blocked_ticks']==0 and math.dist(res['return']['feet'],res['return']['start'])<.01
assert res['offside']['blocked_ticks']>45
(dest/'verified-replays.json').write_text(json.dumps(res,indent=2)+'\n')
