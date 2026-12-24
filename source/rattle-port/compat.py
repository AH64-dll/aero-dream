"""Generate a disposable Rust compatibility workspace from this port's Rust-dialect sources."""
import ast,json,sys,shutil,subprocess
from pathlib import Path
src=Path(__file__).resolve().parent
out=Path(sys.argv[1]).resolve()
if out==src or src in out.parents or (out.exists() and any(out.iterdir())):
    sys.exit('Choose a fresh, empty output directory outside the source tree.')
out.mkdir(parents=True,exist_ok=True)
members=[]
native=out/'native'
native.mkdir(exist_ok=True)
for c in sorted(src.glob('*/src/*.c')):
    obj=native/(c.stem+'.o')
    subprocess.run(['cc','-fPIC',f'-ffile-prefix-map={src}=/aero/source','-c',c,'-o',obj],check=True)
    subprocess.run(['ar','rcs',native/('lib'+c.stem+'.a'),obj],check=True)
(out/'.cargo').mkdir(exist_ok=True)
flags=['-L',str(native),'--remap-path-prefix',f'{src}=/aero/source','--remap-path-prefix',f'{out}=/aero/compat']
flags+=['-l'+lib for lib in ('interrupt','gate','isolated','media','crypto','EGL','OpenGL','SDL2','z','dl')]
(out/'.cargo/config.toml').write_text('[build]\nrustflags='+json.dumps(flags,ensure_ascii=False)+'\n')
# Swappable rules need Rattle's own heap and joined objects, so only the native build has them.
NATIVE_ONLY={'hot_rules','hot_module','hot_host','hot_trial','aero_app_live'}
for build in sorted(src.glob('*/BUILD.bazel')):
    if build.parent.name in NATIVE_ONLY: continue
    values={}
    for stmt in ast.parse(build.read_text()).body:
        if isinstance(stmt,ast.Assign):
            values[stmt.targets[0].id]=ast.literal_eval(stmt.value)
            continue
        call=stmt.value
        if call.func.id not in ('rattle_binary','rattle_library'): continue
        lib=call.func.id=='rattle_library'
        args={k.arg:k.value for k in call.keywords}
        name=ast.literal_eval(args['name'])
        if name in members: name=build.parent.name+'_'+name
        members.append(name)
        folder=out/name
        folder.mkdir(exist_ok=True)
        for f in build.parent.glob('src/**/*.rt'):
            target=(folder/f.relative_to(build.parent)).with_suffix('.rs')
            target.parent.mkdir(exist_ok=True,parents=True)
            body=f.read_text(encoding='utf8').replace('#![dialect(Rust)]','').replace('RefCStr','CStr')
            body=body.replace(".as_os_str().as_bytes()",".as_os_str().as_encoded_bytes()")
            if name=='session' and f.name=='lib.rt' and int(subprocess.check_output(['rustc','-V'],text=True).split('.')[1])<89:
                body='#![feature(file_lock)]\n'+body
            if not target.exists() or target.read_text()!=body: target.write_text(body)
        deps=args['deps']
        deps=values[deps.id] if isinstance(deps,ast.Name) else ast.literal_eval(deps)
        root=ast.literal_eval(args['root']) if 'root' in args else ('src/lib.rt' if lib else 'src/main.rt')
        manifest=f'[package]\nname="{name}"\nversion="0.1.0"\nedition="2021"\nautolib=false\nautobins=false\n'
        manifest+=('[lib]' if lib else '[[bin]]')+f'\nname="{name}"\npath="{root[:-3]}.rs"\n[dependencies]\n'
        for d in deps:
            if d.startswith('@'): continue
            key=d.split(':')[-1].strip('/')
            manifest+=f'{key}={{path="../{key}"}}\n'
        (folder/'Cargo.toml').write_text(manifest)
shutil.copytree(src/'distribution/resources',out/'target/debug/resources',dirs_exist_ok=True)
# Turn otherwise dormant value-only fixtures into independent, named checks.
import re
runner=out/'audit'
runner.mkdir(exist_ok=True)
groups=['cases_'+s for s in ('app','content','render','session','sim')]
deps=groups+['composition','session_core']
(runner/'Cargo.toml').write_text('[package]\nname="audit"\nversion="0.1.0"\nedition="2021"\n[[bin]]\nname="audit"\npath="main.rs"\n[dependencies]\n'+''.join(f'{d}={{path="../{d}"}}\n' for d in deps))
members.append('audit')
code="""fn main(){
 let b=composition::Boot::open(true).unwrap();
 let base=cases_sim::Base::new(&b.root);
 let ctx=session_core::SessionContext{assets:&b.campaign,resources:&b.root,authority:&b.ids.authority,build:&b.ids.image,session:&b.ids.session,shader:&b.ids.presentation,layout:&b.layout};
 let lobby=b.text("fixtures/content/src/lobby.aero").unwrap();
 let art=std::path::Path::new("resources/fixtures/content/src/sceneart");
 let tmp=std::env::temp_dir().join(format!("aero-check-{}",std::process::id()));
 std::fs::create_dir(&tmp).unwrap();
 let mut failed=0;
 macro_rules! check {($name:expr,$call:expr)=>{{
   if std::panic::catch_unwind(||$call).is_err(){failed+=1;println!("FAIL {}",$name)}else{println!("PASS {}",$name)}
 }}}
"""
args={'':'','b:&Base':'&base','root:&Root':'&b.root','root:&resources::Root':'&b.root','root:&resources::Root,sceneart:&Path':'&b.root,art','root:&resources::Root,sceneart:&Path,unused_dir:&Path':'&b.root,art,&tmp.join("tamper")','s:&str':'lobby','lobby:&str':'lobby','lobby:&str,cache:&Path':'lobby,&tmp.join("CASE")','lobby:&str,owned_dir:&Path':'lobby,&tmp','root:&Path,session:&str':'&tmp,&b.ids.session','c:&SessionContext':'&ctx','ctx:&SessionContext':'&ctx','a:&CampaignAssets,m:&[I]':'&b.campaign,&base.route'}
for group in groups:
    for f in sorted((src/group/'src').glob('*.rt')):
        if f.stem=='lib': continue
        for name,sig in re.findall(r'^pub fn (\w+)\(([^)]*)\)',f.read_text(),re.M):
            key=f'{group}::{f.stem}::{name}'
            call=key+'('+args[sig].replace('CASE',name)+')'
            if group=='cases_app': call='assert!('+call+'.unwrap())'
            code+=f' check!("{key}",{call});\n'
(runner/'main.rs').write_text(code+"""std::fs::remove_dir_all(tmp).unwrap();assert_eq!(failed,0);}""")
(out/'Cargo.toml').write_text('[workspace]\nresolver="2"\nmembers='+json.dumps(members)+'\n[profile.dev]\ndebug=0\nincremental=false\n')
