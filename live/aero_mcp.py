#!/usr/bin/env python3
"""MCP server (stdio) that lets an agent see and edit the Aero Dream game that is running. Needs only Python 3."""
import base64,json,os,struct,sys,time,uuid,zlib
from pathlib import Path
sys.path.insert(0,str(Path(__file__).resolve().parent))
from aero_live import HOT,SRC,digest,put
def ask(op,**rest):
    """One request to the game. Raises if it refuses, or if no game answers."""
    if not HOT.exists():raise RuntimeError('No game is running. Start one with live/aero_live.py')
    i=uuid.uuid4().hex[:12];req,ans=HOT/f'req-{i}.json',HOT/f'ans-{i}.json';put(req,json.dumps({'op':op,**{k:v for k,v in rest.items() if v is not None}}));end=time.monotonic()+5
    while time.monotonic()<end:
        if ans.exists():
            r=json.loads(ans.read_text());ans.unlink()
            if not r['ok']:raise RuntimeError(r['error'])
            return r['result']
        time.sleep(.002)
    req.unlink(missing_ok=True);raise RuntimeError('The game did not answer in 5 s. Is it running? Start it with live/aero_live.py')
def look(a):
    r=ask('look')
    if a.get('brief'):r={k:r[k] for k in ('revision','rules_code','player','recent_events')}
    return r
def edit(a):return ask('edit',expected_revision=a['expected_revision'],rules=a.get('rules'),move=a.get('move'))
def undo(a):return ask('undo',expected_revision=a['expected_revision'])
def simulate(a):return ask('simulate',inputs=a['inputs'],rules=a.get('rules'),move=a.get('move'))
def screenshot(a):
    f=HOT/ask('capture')['file'];raw=f.read_bytes();f.unlink();_,size,_,px=raw.split(b'\n',3);w,h=map(int,size.split())
    rows=b''.join(b'\0'+px[y*w*3:(y+1)*w*3] for y in range(h));chunk=lambda t,d:struct.pack('>I',len(d))+t+d+struct.pack('>I',zlib.crc32(t+d))
    return b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2,0,0,0))+chunk(b'IDAT',zlib.compress(rows,3))+chunk(b'IEND',b'')
def code_result(a):
    """Waits for the watcher's verdict on exactly the source that is on disk now."""
    end=time.monotonic()+a.get('wait_seconds',20);f=HOT/'build.json';want=digest()
    while time.monotonic()<end:
        if f.exists() and (r:=json.loads(f.read_text()))['source']==want:
            if r['ok']:
                while time.monotonic()<end and (g:=ask('look'))['rules_code']!=r['module']:
                    if r['module'] in g['rules_code_note']:r.update(ok=False,message=g['rules_code_note']);break
                    time.sleep(.01)
            return {k:r[k] for k in ('ok','module','message','total_ms')}
        time.sleep(.02)
    raise RuntimeError('No verdict on this source. Either nothing was changed since the game started, or live/aero_live.py is not running.')
O=lambda props,req=():{'type':'object','properties':props,'required':list(req),'additionalProperties':False}
REV={'type':'integer','description':'The revision from your last look. The edit is refused if someone else has edited since.'}
RULES={'type':'object','description':'Rule names and new values, such as {"gravity_per_tick":9}. look lists every rule. 60 ticks are one second.'}
MOVE={'type':'object','description':'Object ids and new [x_mm, z_mm], such as {"east-valve":[1500,-2500]}. Only valves, memories, toys and beacons move.'}
KEYS={'side','forward','turn'};ACT=('interact','attack','jump','dash','dive','glide','slide','tune','swap','retry','interrupt')
INPUT=O({'ticks':{'type':'integer','description':'How long to hold it, default 1'},**{k:{'type':'integer','enum':[-1,0,1]} for k in sorted(KEYS)},**{k:{'type':'boolean'} for k in ACT}})
TOOLS=[('look','See the running game: player, objects in this area, rules, recent events and the revision that edits need.',O({'brief':{'type':'boolean','description':'Leave out the rules and objects'}}),look),
 ('screenshot','A picture of what the player sees now.',O({}),screenshot),
 ('edit','Change rules or move objects in the running game. It takes effect at once, with no rebuild. Refused edits change nothing.',O({'expected_revision':REV,'rules':RULES,'move':MOVE},['expected_revision']),edit),
 ('undo','Take back the latest edit. It counts as a new revision.',O({'expected_revision':REV},['expected_revision']),undo),
 ('simulate',"Play inputs on a copy of the game, optionally with rules or moves that you're considering. The player's game is not touched. At most 1200 ticks.",O({'inputs':{'type':'array','items':INPUT},'rules':RULES,'move':MOVE},['inputs']),simulate),
 ('code_result',f'After you edit gameplay code in {SRC}, wait for the verdict: live in the game, or refused with the compiler error or crash.',O({'wait_seconds':{'type':'number'}}),code_result)]
def call(name,args):
    try:
        f=next((t[3] for t in TOOLS if t[0]==name),None)
        if not f:raise RuntimeError(f'unknown tool {name}')
        r=f(args);c={'type':'image','data':base64.b64encode(r).decode(),'mimeType':'image/png'} if isinstance(r,bytes) else {'type':'text','text':json.dumps(r)};return {'content':[c],'isError':False}
    except (RuntimeError,KeyError,OSError,ValueError) as e:return {'content':[{'type':'text','text':f'missing {e}' if isinstance(e,KeyError) else str(e)}],'isError':True}
def main():
    for line in sys.stdin:
        try:m=json.loads(line)
        except ValueError:print(json.dumps({'jsonrpc':'2.0','id':None,'error':{'code':-32700,'message':'parse error'}}),flush=True);continue
        if 'id' not in m:continue
        k,p=m.get('method'),m.get('params') or {};r=e=None
        if k=='initialize':r={'protocolVersion':p.get('protocolVersion','2025-06-18'),'capabilities':{'tools':{}},'serverInfo':{'name':'aero-live','version':'0.1.0'},'instructions':'Look first. Prefer edit for numbers and positions. Change code only for new behavior, then call code_result.'}
        elif k=='ping':r={}
        elif k=='tools/list':r={'tools':[{'name':n,'description':d,'inputSchema':s} for n,d,s,_ in TOOLS]}
        elif k=='tools/call':r=call(p.get('name'),p.get('arguments') or {})
        else:e={'code':-32601,'message':f'no method {k}'}
        print(json.dumps({'jsonrpc':'2.0','id':m['id'],**({'error':e} if e else {'result':r})}),flush=True)
if __name__=='__main__':main()
