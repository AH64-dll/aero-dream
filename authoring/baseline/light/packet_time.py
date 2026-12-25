"""Separate slow gravity-wave energy and faster capillary photon transport in enclosed/roof water.
The live deterministic heightfield and animal impulses remain at their actual timestep; only the 
optical distribution of sky illumination over a submerged receiver uses this dispersion split."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists()else p
 for q in [r/'distribution/resources/shaders/pond-optics.frag',p/'resources/shaders/pond-optics.frag']:
  if not q.is_file():continue
  replace(q,'float f1=bankResult(p*1.58,seconds*.93).z;', '''float swellTime=seconds*(spectrum==4?.95:.29);
            float f1=bankResult(p*1.58,swellTime*.93).z;''')
  replace(q,'float f2=bankResult(rot*p*1.97+vec2(.29,.62),seconds*1.13+.36).z;','float f2=bankResult(rot*p*1.97+vec2(.29,.62),swellTime*1.13+.36).z;')
  replace(q,'float f3=bankResult(p*.68+vec2(-.48,.64),seconds*.71).z;','float f3=bankResult(p*.68+vec2(-.48,.64),swellTime*.71).z;')
  replace(q,'float fold=smoothstep(1.11,2.51,photon)*openFold*(1.-smoothstep(.027,.13,footprint));','''float aliasGuard=1.-smoothstep(.022,.105,footprint);
            // Shorter capillary wave packets occupy a different angular band. Disperse 
            // their caustics within the broad illuminated patches, not the solver's height.
            vec2 fineUV=rot*(bedPos-wakeJ.xy)*1.26+receiver*.085;
            float q=photonFlux(fineUV,seconds*4.40)*wakeJ.z;
            float thin=smoothstep(1.18,2.55,q);
            float fold=(smoothstep(1.11,2.51,photon)*.42+thin*(spectrum==4?1.45:.88))*(.22+.78*openFold)*aliasGuard;''')
  replace(q,'vec3 fineMesh=mediumWhite*poolLight.x*.48*realSun*nearBed*fold;', '''float capGain=spectrum==4?.55:.87;
            vec3 fineMesh=mediumWhite*poolLight.x*capGain*realSun*nearBed*fold;''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
