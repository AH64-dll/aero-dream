#!/usr/bin/env python3
"""Play Aero Dream while people and agents edit it.

  live/aero_live.py [GAME OPTIONS]   build and start the game, then watch the rules code until the game closes
  live/aero_live.py once             build, try and publish the current rules code once, for a running game

Save a file in source/rattle-port/simulation/src and the running game picks it up. A build error, or a crash in
the trial, leaves the game on the rules that it was already running. live/aero_mcp.py lets agents do the rest.
"""
import hashlib,json,os,re,shutil,signal,subprocess,sys,time
from pathlib import Path
import rattle
from rattle import PORT,WORK
SRC=PORT/'simulation/src';LIVE=WORK/'live';HOT=LIVE/'hot'
def stamp():
    try:return {f:f.stat().st_mtime_ns for f in SRC.rglob('*.rt')}
    except FileNotFoundError:return None # An editor is replacing a file.
def digest():
    h=hashlib.sha256()
    for f in sorted(SRC.rglob('*.rt')):h.update(f.name.encode()+b'\0'+f.read_bytes()+b'\0')
    return h.hexdigest()
def put(path,text):
    tmp=path.with_name(path.name+f'.{os.getpid()}.tmp');tmp.write_text(text);tmp.replace(path)
def publish():
    """Builds the rules, tries them in another process and hands them to the game. Records the answer for agents."""
    t=time.monotonic();source=digest();ok,why=rattle.build('//hot_rules:hot.so');built=time.monotonic()-t;name=''
    if ok:
        n=max([int(m[1]) for p in HOT.iterdir() if (m:=re.match(r'rules-(\d+)\.',p.name))],default=0)+1
        name=f'rules-{n}.so';shutil.copy(PORT/'bazel-bin/hot_rules/hot.so',HOT/name);state=HOT/'state.json'
        try:
            p=subprocess.run([str(LIVE/'hot_trial'),str(HOT/name)]+([str(state)] if state.exists() else []),capture_output=True,text=True,timeout=2)
            ok,why=p.returncode==0,(p.stdout if p.returncode==0 else p.stderr).strip()[:2000]
        except subprocess.TimeoutExpired:ok,why=False,'trial: no answer in 2 s, probably an endless loop'
        if ok:put(HOT/'current',name)
        else:(HOT/name).rename(HOT/(name+'.refused'));name=''
    total=time.monotonic()-t;put(HOT/'build.json',json.dumps({'source':source,'ok':ok,'module':name,'message':why,'build_ms':round(built*1e3),'total_ms':round(total*1e3)}))
    print(f'published {name}: {total*1e3:.0f} ms (build {built*1e3:.0f}) | {why}' if ok else f'REFUSED after {total*1e3:.0f} ms, the game keeps its current rules:\n{why}',flush=True);return ok
def prepare():
    ok,why=rattle.build('//hot_rules:hot.so','//hot_trial','//aero_app_live','//release_descriptor')
    if not ok:sys.exit(why)
    shutil.rmtree(LIVE,ignore_errors=True);HOT.mkdir(parents=True)
    for b in ('hot_trial','aero_app_live','release_descriptor'):shutil.copy(PORT/f'bazel-bin/{b}/{b}',LIVE/b)
    shutil.copytree(PORT/'distribution/resources',LIVE/'resources')
    head=subprocess.run(['git','rev-parse','HEAD'],cwd=PORT,capture_output=True,text=True).stdout.strip()
    # Bazel's links lead outside the source, and the descriptor only fingerprints source.
    subprocess.run([str(LIVE/'release_descriptor'),head,str(PORT),str(LIVE/'resources'),str(LIVE/'aero-release.json')],check=True)
def main():
    args=sys.argv[1:]
    if args[:1]==['once']:sys.exit(not publish())
    if args[:1] in (['-h'],['--help']):sys.exit(__doc__)
    lock=WORK/'game.pid';WORK.mkdir(exist_ok=True)
    if lock.exists() and Path(f'/proc/{lock.read_text()}/comm').exists() and 'aero_app_live' in Path(f'/proc/{lock.read_text()}/comm').read_text():sys.exit('A live game is already running. Close it first.')
    prepare();old=stamp();game=subprocess.Popen([str(LIVE/'aero_app_live'),'adventure',*args],cwd=LIVE,env=dict(os.environ,AERO_HOT_DIR=str(HOT)));put(lock,str(game.pid))
    print(f'The game is running. Watching {SRC}',flush=True);signal.signal(signal.SIGTERM,lambda *_:sys.exit(0))
    try:
        while game.poll() is None:
            time.sleep(.03);new=stamp()
            if new and new!=old:old=new;publish()
    except KeyboardInterrupt:pass
    finally:
        if game.poll() is None:game.terminate();game.wait()
        lock.unlink(missing_ok=True)
    sys.exit(max(game.returncode,0))
if __name__=='__main__':main()
