from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 replace(r/'scene/src/document.rt','Some("diffuse-pond")=>6,','Some("diffuse-pond")=>6,Some("diffuse-pool")=>7,')
 replace(r/'renderer/src/sky.rt','if spectrum==6{2}else{spectrum}','if spectrum==6{2}else if spectrum==7{4}else{spectrum}')
 replace(r/'renderer/src/sky.rt','i32::from(spectrum==6)','i32::from(spectrum==6||spectrum==7)')
 for q in [r/'distribution/resources/shaders/pond-optics.frag',p/'resources/shaders/pond-optics.frag']:
  if not q.is_file():continue
  replace(q,'radiance=directBed*trans+amb*(1.-trans)+forwardScatter;','''// Multidirectional, attenuated sky patches brighten only the uncovered optical path.
            float beamGate=smoothstep(.40,.95,shaft)*(1.-smoothstep(.15,.72,envOcc));
            float spectralCross=smoothstep(.45,1.35,(f1+f2)*.58)*smoothstep(.63,1.51,f3);
            vec3 skyScatter=vec3(.92,.97,1.)*poolLight.x*.43*beamGate*bedFrac*spectralCross;
            radiance=directBed*trans+amb*(1.-trans)+forwardScatter+skyScatter;''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
