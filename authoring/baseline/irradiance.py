from pathlib import Path
import sys
root=Path(sys.argv[1])/'source'
def apply(name,pairs):
 f=root/name;s=f.read_text()
 for a,b in pairs:assert s.count(a)==1,(name,a);s=s.replace(a,b)
 f.write_text(s)
D='rattle-port/renderer/src/daylight.rt';V='rattle-port/scene/src/document.rt'
init=('pub struct StripEmitter{pub facing:','pub struct StripEmitter{pub specular_fraction:f32,pub facing:')
apply(D,[init,(' if !e.facing.iter().all',' if !(0.0..=1.).contains(&e.specular_fraction)||!e.facing.iter().all'),('p.v3(&format!("stripFace[{i}]"),e.facing);','p.scalar(&format!("stripSpecular[{i}]"),e.specular_fraction);p.v3(&format!("stripFace[{i}]"),e.facing);'),('uniform int stripCount;uniform vec3 stripA','uniform int stripCount;uniform float stripSpecular[8];uniform vec3 stripA'),('lightWaterPath(p,p+s)*highlight','lightWaterPath(p,p+s)*stripSpecular[i]*highlight')])
apply(V,[init,('"power","range","facing"]','"power","range","facing","specular_fraction"]'),('strips[strip_count]=StripEmitter{facing:','strips[strip_count]=StripEmitter{specular_fraction:opt(s,"specular_fraction")?.map(|v|number(v,0.,1.)).transpose()?.unwrap_or(1.),facing:')])
for f in['rattle-port/aero_lab/src/io_host.rt','explorer/aero_explore/src/render.rt']:apply(f,[('StripEmitter{facing:e.facing','StripEmitter{specular_fraction:e.specular_fraction,facing:e.facing')])
