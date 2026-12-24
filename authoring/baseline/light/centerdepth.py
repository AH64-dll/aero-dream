from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 replace(r/'renderer/src/film_grade.rt','vec3 viewPos(vec2 st){float d=depth(st);return','''vec3 viewPos(vec2 st){vec2 dim=vec2(textureSize(sourceDepth,0));st=(clamp(floor(st*dim),vec2(0.),dim-1.)+.5)/dim;float d=depth(st);return''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
