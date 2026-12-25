"""Finds the bootstrapped Rattle toolchain and runs its Bazel on the engine source."""
import os,re,shutil,subprocess,sys
from pathlib import Path
ROOT=Path(__file__).resolve().parent.parent;PORT=ROOT/'source/rattle-port';WORK=ROOT/'.rattle'
# Holds aero-rattle-upstream/ (with rattle/build/rattle), bin/bazel and cache/.
TOOLS=Path(os.environ.get('AERO_RATTLE_TOOLS',ROOT.parent/'runs/3237c149/A/fresh'))
def ready():
    if not (TOOLS/'aero-rattle-upstream/rattle/build/rattle').exists():sys.exit(f'No Rattle toolchain in {TOOLS}. Set AERO_RATTLE_TOOLS.')
    WORK.mkdir(exist_ok=True);link=ROOT/'source/rattle'
    if not link.exists():link.unlink(missing_ok=True);link.symlink_to(TOOLS/'aero-rattle-upstream')
    if not (WORK/'repos').exists():
        tmp=WORK/'repos.tmp';shutil.rmtree(tmp,ignore_errors=True);shutil.copytree(TOOLS/'cache/cache/repos/v1',tmp);tmp.rename(WORK/'repos')
def build(*targets):
    """(ok, compiler errors). The toolchain folder itself is only read."""
    ready();env={'HOME':os.environ['HOME'],'PATH':f"{os.environ['HOME']}/.cargo/bin:/usr/bin:/bin",'USER':os.environ.get('USER','')}
    cmd=[str(TOOLS/'bin/bazel'),f'--output_user_root={WORK}/out','--host_jvm_args=-Xmx2g','build',f'--repository_cache={WORK}/repos','--jobs=6','--local_resources=memory=9000',*targets]
    p=subprocess.run(cmd,cwd=PORT,env=env,capture_output=True,text=True);text=re.sub(r'\x1b\[[0-9;]*m','',p.stderr)
    if p.returncode==0:return True,''
    # Several build steps report the same mistake, so keep each distinct message once.
    seen=[]
    for m in re.finditer(r'^error.*?(?=^found \d+ error|^ERROR|^Use --|\Z)',text,re.M|re.S):
        if m[0].strip() not in seen:seen.append(m[0].strip())
    return False,('\n'.join(seen) or text[-3000:])[:4000]
if __name__=='__main__':
    ok,why=build(*(sys.argv[1:] or ['//aero_app']));print('ok' if ok else why);sys.exit(not ok)
