"""Bounded shallow subsurface focal grains. Two projected wave cells decorrelate crests from deep scattering."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port'if(p/'source/rattle-port').exists()else p;w=r/'renderer/src/world_gpu.rt'
 needle='source+=vec3(1.98,1.92,1.67)*crest;'
 replace(w,needle,needle+'''
     // Resolving the convergent field within the top layer of the medium, not a
     // strip on the image. Position, depth and changing wave atlas set each crest.
     vec2 st2=mat2(.91,.415,-.415,.91)*samplePos.xz*.97+vec2(.28,.49)*depth;
     float fine=tankWeb(st2,storyTime*4.27+.60);
     float edge=smoothstep(1.02,2.38,fine)*(.36+.64*smoothstep(.69,1.94,web));
     float shallow=exp(-1.79*depth)*(.40+.60*h);
     source+=vec3(2.88,3.52,3.2)*shallow*edge;''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
