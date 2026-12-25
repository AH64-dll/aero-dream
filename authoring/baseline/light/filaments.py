"""Tight refractive networks where sun hits a real receiver, with automatic footprint fade."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 for q in [r/'distribution/resources/shaders/pond-optics.frag',p/'resources/shaders/pond-optics.frag']:
  if not q.is_file():continue
  replace(q,'vec3 trans=exp(-dpath*vec3(1.86,.76,.53));','vec3 trans=exp(-dpath*(spectrum==2?vec3(1.86,.76,.53):vec3(3.62,.87,.57)));')
  replace(q,'radiance=directBed*trans+amb*(1.-trans)+forwardScatter+skyScatter+skyShade;','''// High-frequency folds are sampled from the existing refracted-ray footprint,
            // independently of its low-frequency energy. Preserve only broken, resolved
            // folds on real shallow receivers. Jacobi / depth correction preserves
            // causal response to an entering moving object and projects to the floor.
            vec2 receiver=(bedPos-wakeJ.xy)*(.59+.13*dep);
            receiver+=.067*vec2(f1-1.,f2-1.);float photon=photonFlux(receiver,seconds*3.20)*wakeJ.z;
            float openFold=smoothstep(.81,1.44,f3)*(.35+.65*smoothstep(.66,1.17,f2));
            float fold=smoothstep(1.11,2.51,photon)*openFold*(1.-smoothstep(.027,.13,footprint));
            vec3 mediumWhite=spectrum==2?vec3(.91,.99,1.):vec3(.42,.89,.92);
            float realSun=clamp(.14+.86*shaft,0.,1.);float nearBed=bedFrac*exp(-.38*max(0.,dep-.45));
            vec3 fineMesh=mediumWhite*poolLight.x*.48*realSun*nearBed*fold;
            vec3 chroma=spectrum==2?vec3(1.):vec3(.49,.91,.97);
            radiance=directBed*trans+amb*(1.-trans)+(forwardScatter+skyScatter)*chroma+skyShade+fineMesh;''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
