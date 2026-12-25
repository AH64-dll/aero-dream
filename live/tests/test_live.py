#!/usr/bin/env python3
"""End-to-end check of the live link against a real game window, over the same MCP pipe that an agent uses.

Takes under a minute once the game is built. It edits simulation/src/adventure.rt and always puts it back.
"""
import base64,json,os,subprocess,sys,time
from pathlib import Path
R=Path(__file__).resolve().parents[2];sys.path.insert(0,str(R/'live'))
from aero_live import SRC,HOT
class Agent:
    def __init__(s):s.p=subprocess.Popen([sys.executable,str(R/'live/aero_mcp.py')],stdin=subprocess.PIPE,stdout=subprocess.PIPE,text=True);s.n=0
    def rpc(s,m,**p):s.n+=1;s.p.stdin.write(json.dumps({'jsonrpc':'2.0','id':s.n,'method':m,'params':p})+'\n');s.p.stdin.flush();return json.loads(s.p.stdout.readline())['result']
    def tool(s,name,**a):
        t=time.monotonic();r=s.rpc('tools/call',name=name,arguments=a);s.ms=(time.monotonic()-t)*1e3;c=r['content'][0]
        return (not r['isError'],c['text'] if r['isError'] else json.loads(c['text']) if c['type']=='text' else base64.b64decode(c['data']))
def check(name,good,detail=''):
    print(('PASS ' if good else 'FAIL ')+name,detail,flush=True);check.bad+=not good
check.bad=0;F=SRC/'adventure.rt';orig=F.read_text();log=open(R/'.rattle/test.log','w')
game=subprocess.Popen([sys.executable,'-u',str(R/'live/aero_live.py'),'--size','960x540'],stdout=log,stderr=subprocess.STDOUT,env=dict(os.environ,SDL_AUDIODRIVER='dummy'))
try:
    a,b=Agent(),Agent();check('handshake',a.rpc('initialize')['serverInfo']['name']=='aero-live' and len(a.rpc('tools/list')['tools'])==6)
    end=time.time()+60
    while 'The game is running' not in (R/'.rattle/test.log').read_text() and time.time()<end and game.poll() is None:time.sleep(.05)
    pid=(R/'.rattle/game.pid').read_text();time.sleep(1.5)
    ok,v=a.tool('look');check('look',ok and v['player']['area']=='deep-end' and len(v['objects_here'])>3,f'{a.ms:.0f} ms');rev=v['revision'];first=v
    ok,before=a.tool('screenshot');check('screenshot',ok and before[:4]==b'\x89PNG',f'{a.ms:.0f} ms');(R/'.rattle/before.png').write_bytes(before)
    ok,r=a.tool('edit',expected_revision=rev,move={'central-valve':[900,-2600]});check('move an object',ok and r['revision']==rev+1,f'{a.ms:.0f} ms {r}')
    ok,v=a.tool('look');at=next(o['center'] for o in v['objects_here'] if o['id']=='central-valve');check('the object moved',at[0]==900 and at[2]==-2600,str(at))
    ok,after=a.tool('screenshot');check('the picture changed',ok and after!=before);(R/'.rattle/after.png').write_bytes(after)
    ok,r=b.tool('edit',expected_revision=rev,rules={'gravity_per_tick':9});check('a stale second agent is refused',not ok and 'stale' in r,r)
    for what,k in {'overlap':dict(move={'central-valve':[2000,-2000]}),'outside the room':dict(move={'central-valve':[9000,0]}),'fixed object':dict(move={'drain':[0,0]}),'bad value':dict(rules={'gravity_per_tick':999}),'unknown rule':dict(rules={'nope':1}),'wrong type':dict(rules={'gravity_per_tick':'x'}),'nothing':{}}.items():
        ok,r=a.tool('edit',expected_revision=rev+1,**k);check('refused: '+what,not ok,r)
    ok,v=a.tool('look');check('refusals changed nothing',v['revision']==rev+1)
    ok,r=b.tool('edit',expected_revision=rev+1,rules={'gravity_per_tick':9});check('second agent edits after looking',ok,str(r))
    jump=[{'jump':True},{'ticks':60}]
    top=lambda **k:(lambda o,s:next((e['tick'] for e in s['events'] if e['kind']=='jump'),None) if o else s)(*a.tool('simulate',inputs=jump,**k));check('simulate',top() is not None,f'{a.ms:.0f} ms')
    ok,w=a.tool('simulate',inputs=[{'forward':1,'ticks':10}]);z0=w['player']['z_mm'];ok,v2=a.tool('look');check('simulate leaves the player alone',v2['player']['z_mm']==v['player']['z_mm'] and z0!=v['player']['z_mm'],f'copy walked to z={z0}')
    for i in (2,3):ok,r=a.tool('undo',expected_revision=rev+i)
    ok,v=a.tool('look');check('undo twice restores the rules',v['rules']==first['rules'] and v['objects_here']==first['objects_here'])
    ok,r=a.tool('undo',expected_revision=v['revision']);check('undo has an end',not ok,r)
    A='let span=if i.side!=0&&i.forward!=0{71}else{100};';assert orig.count(A)==1
    def code(text):F.write_text(text);return a.tool('code_result')
    ok,r=code(orig.replace(A,A.replace('{100}','{200}')));check('new code goes live',ok and r['ok'],f"{a.ms:.0f} ms {r}")
    ok,w=a.tool('simulate',inputs=[{'forward':1,'ticks':10}]);check('the game runs the new code',w['player']['z_mm']-v['player']['z_mm']==2*(z0-v2['player']['z_mm']),f"z={w['player']['z_mm']}")
    ok,r=code(orig.replace(A,A.replace('{100}','{100')));check('compile error is reported',ok and not r['ok'] and 'adventure.rt' in r['message'],f'{a.ms:.0f} ms '+r['message'].split(chr(10))[0])
    ok,r=code(orig.replace(A,A+'let z=[1,2];let k=self.tick as usize+5;if z[k]>9{self.hp=1}'));check('crash is refused',ok and not r['ok'],f"{a.ms:.0f} ms {r['message'][:80]!r}")
    ok,r=code(orig.replace(A,A+'while self.hp<9{self.vy+=0;}'));check('endless loop is refused',ok and not r['ok'],f"{a.ms:.0f} ms {r['message']}")
    ok,r=code(orig);check('original code is back',ok and r['ok'],f'{a.ms:.0f} ms')
    check('same game process throughout',(R/'.rattle/game.pid').read_text()==pid and Path(f'/proc/{pid}').exists(),pid)
finally:
    F.write_text(orig);game.terminate();game.wait(10)
ok,r=a.tool('look');check('a closed game is a clear error',not ok,r)
left=[p.name for p in HOT.glob('req-*')]+[p.name for p in HOT.glob('ans-*')];check('no leftover requests',not left,str(left))
print('all passed' if not check.bad else f'{check.bad} FAILED');sys.exit(bool(check.bad))
