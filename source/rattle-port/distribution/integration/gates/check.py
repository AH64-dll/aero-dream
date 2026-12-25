"""Execute a fixed verification bundle. No manifest field is executed as a command.
Review attestations are local records, not cryptographic identity proof. Gate output cannot self-approve.
"""
import argparse,csv,datetime,hashlib,json,pathlib,re,shutil,subprocess,sys,time
P=argparse.ArgumentParser();P.add_argument('gate',choices=['G0','G1','G2','G3','G4']);P.add_argument('--manifest',required=True,type=pathlib.Path);P.add_argument('--out',type=pathlib.Path);P.add_argument('--checkout',default='.',type=pathlib.Path);args=P.parse_args()
base=args.checkout.resolve();mf=args.manifest.resolve();digest=lambda b:hashlib.sha256(b).hexdigest()
out=(args.out or (pathlib.Path('reports')/args.gate/'runs'/str(time.time_ns()))).resolve()
out.mkdir(parents=True,exist_ok=False);checks=[]
def test(k,ok,details=''):checks.append(dict(id=k,status='pass' if ok else 'fail',details=str(details)))
def command(k,cmd):
 try:r=subprocess.run(cmd,cwd=base,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=1200);(out/(k+'.log')).write_bytes(r.stdout);test(k,r.returncode==0,r.returncode)
 except Exception as e:test(k,False,e)
def inside(f):
 p=(mf.parent/f).resolve();return p if p.is_relative_to(mf.parent) else None
try:
 raw=mf.read_bytes();manifest=json.loads(raw);candidate=manifest['candidate']
 actual=subprocess.check_output(['git','rev-parse','HEAD'],cwd=base,text=True).strip()
 test('gate-identity',args.gate==manifest['gate'] and manifest['schema']==1)
 test('candidate',actual==candidate and bool(re.fullmatch('[0-9a-f]{40}',candidate)),actual)
 test('tracked-clean',not subprocess.check_output(['git','status','--porcelain','--untracked-files=no'],cwd=base).strip())
 root_files=manifest['source_inputs'];test('frozen-inputs',bool(root_files) and all(not pathlib.Path(k).is_absolute() and (base/k).resolve().is_relative_to(base) and digest((base/k).read_bytes())==v for k,v in root_files.items()))
 command('format',['cargo','fmt','--all','--','--check']);command('strict-lint',['cargo','clippy','--offline','--locked','--workspace','--all-targets','--','-D','warnings']);command('units',['cargo','test','--offline','--locked','--workspace'])
 command('contracts',['cargo','run','--offline','--locked','-p','xtask','--','probe','G0'])
 command('headless',['cargo','check','--offline','--locked','-p','aero-app','--no-default-features','--features','headless'])
 command('shipping',['cargo','check','--offline','--locked','-p','aero-app','--no-default-features','--features','shipping'])
 command('developer',['cargo','check','--offline','--locked','-p','aero-app','--no-default-features','--features','developer'])
 reviewers=dict(A='F',B='D',C='B',D='C',E='A',F='E')
 def receipt(ref,expected_fields):
  path=inside(ref['path'])
  if not path or not path.is_file() or digest(path.read_bytes())!=ref['sha256']:return False
  signed=json.loads(path.read_bytes())
  if not all(signed.get(k)==v for k,v in expected_fields.items()):return False
  evidence=signed.get('evidence',[])
  return bool(evidence) and all((p:=inside(v['path'])) and p.is_file() and digest(p.read_bytes())==v['sha256'] for v in evidence)
 rows=manifest.get('receipts',{})
 for owner,peer in reviewers.items():
  for typ,by in [('owner',owner),('peer',peer)]:
   r=rows.get(owner,{}).get(typ);test(owner+'.'+typ,bool(r) and receipt(r,dict(gate=args.gate,candidate=candidate,seat=owner,by=by,verdict='accept')))
 prov=manifest.get('compatibility',{});ref=inside(prov.get('path',''));valid=bool(ref and ref.is_file() and prov.get('sha256')==digest(ref.read_bytes()));matrix=[]
 if valid:
  matrix=list(csv.DictReader(ref.read_text().splitlines()));known={(r['provider'],r['consumer'],r['contract']) for r in csv.DictReader((base/'docs/engine-plan/templates/compatibility.csv').read_text().splitlines())}
  valid={(r['provider'],r['consumer'],r['contract']) for r in matrix}==known and len(matrix)==len(known) and all(r['gate']==args.gate and r['producer_hash']==candidate and r['consumer_hash']==candidate and r['status']=='verified' and r['positive_result'] and r['negative_result'] for r in matrix)
 test('producer-consumer-matrix',valid,len(matrix))
 for by in ['F','A']:
  r=manifest.get('decisions',{}).get(by);test(by+'.decision',bool(r) and receipt(r,dict(candidate=candidate,gate=args.gate,by=by,verdict='accept')))
 test('manifest-unchanged',digest(raw)==digest(mf.read_bytes()))
except Exception as e:test('manifest-or-runtime',False,repr(e))
ok=bool(checks) and all(c['status']=='pass' for c in checks);result={'gate':args.gate,'pass':ok,'utc':datetime.datetime.now(datetime.timezone.utc).isoformat(),'checks':checks};(out/'result.json').write_text(json.dumps(result,indent=2)+'\n');print(json.dumps({'gate':args.gate,'pass':ok,'output':str(out),'failed':[c['id'] for c in checks if c['status']!='pass']}));sys.exit(0 if ok else 1)
