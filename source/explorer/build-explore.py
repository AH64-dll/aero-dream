"""Compile the isolated player against the exact existing compatibility build's rlibs."""
from pathlib import Path
import sys,re,subprocess,shutil,os
here=Path(__file__).resolve().parent
src,build,out=(Path(a).resolve() for a in sys.argv[1:4]);out.mkdir(parents=True,exist_ok=True)
host=build/'aero_lab_graphical/src/io_host.rs'
# Link the exact frozen snapshot even if the active sibling source has advanced.
p=(host if host.is_file() else src/'aero_lab/src/io_host.rt').read_text()
admit=p[p.index('      let atmosphere=air.map('):p.index('      let frame=g.render_authored_water')]
render="""pub fn configure(g:&mut renderer::OfflineRenderer,d:&scene::document::Document)->Result<(),String>{let air=d.air;let light_art=&d.lighting;let meshes=d.meshes();\n"""+admit+" Ok(())\n}\n"
(here/'aero_explore/src/render.rt').write_text(render)
for f in (here/'aero_explore/src').glob('*.rt'):(out/(f.stem+'.rs')).write_text(f.read_text().replace('#![dialect(Rust)]',''))
if os.environ.get('AERO_TEST_VIRTUAL_SDL')=='1':
 # Compile a separate QA executable: only its virtual SDL producer is synthetic. The actual poll, key mapping,
 # stepping, collision, image rendering and SDL presentation come from the unmodified production program.
 p=out/'main.rs';s=p.read_text().replace('mod nav; mod render;','mod nav; mod render; mod probe_sdl;')
 assert s.count('loop{let k=win.poll()')==1
 p.write_text(s.replace('loop{let k=win.poll()', 'let mut probe_round=0u32;loop{probe_sdl::before_poll(probe_round)?;probe_round+=1;let k=win.poll()'))
 shutil.copy(here/'qa/probe_sdl.rs',out/'probe_sdl.rs')
deps=build/'target/debug/deps';cmd=['rustc','--edition=2021','--crate-name','aero_explore','-C','opt-level=2','-C','debuginfo=0','-L','dependency='+str(deps),'-L',str(build/'native')]
for pkg in ['composition','content','platform','presentation','renderer','scene','storage','wire']:
 opts=sorted(deps.glob('lib'+pkg+'-*.rlib'),key=lambda a:a.stat().st_mtime,reverse=True);assert opts,pkg;cmd+=['--extern',pkg+'='+str(opts[0])]
for s in ('interrupt','gate','isolated','media','crypto','EGL','OpenGL','SDL2','z','dl'):cmd+=['-l',s]
cmd+=[str(out/'main.rs'),'-o',str(out/'aero_explore')];subprocess.run(cmd,check=True)
for f in ['aero-release.json','resources']:
 dest=out/f
 if dest.is_symlink():dest.unlink()
 if not dest.exists():dest.symlink_to(build/'target/debug'/f,target_is_directory=f=='resources')
