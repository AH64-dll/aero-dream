"""Downwelling focused surface light on real immersed curves, distinct from the camera water transport."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port'if(p/'source/rattle-port').exists()else p;w=r/'renderer/src/world_gpu.rt'
 needle='if(tankOn!=0)result=tankMedium(result,pos);'
 replace(w,needle,'''if(incidentWater!=0 && inMedium(pos) && surfaceKind!=5 && col.a>.96){
   // Finite cone skylight entering the aquarium top. For a receiver below water,
   // Snell's law maps the exterior direction onto the actual upper water surface.
   float depth=max(0.,tankMax.y-pos.y);
   vec3 skyDir=unitOr(-sundir+vec3(0.,1.20,0.),vec3(0.,1.,0.));
   vec3 inside=unitOr(-refract(-skyDir,vec3(0.,1.,0.),1./1.333),vec3(0.,1.,0.));
   vec3 top=pos+inside*(depth/max(.43,inside.y));
   vec2 margin=min(top.xz-tankMin.xz,tankMax.xz-top.xz);
   float aperture=smoothstep(-.06,.18,min(margin.x,margin.y));
   vec2 uv=top.xz*1.19;float flux=tankWeb(uv+vec2(.145,-.21)*depth,storyTime*3.85);
   // Focus only the resolved glint and dissipate it with depth; never make a
   // uniform white underside or emit light from an animal. Black remains black.
   float entering=max(0.,dot(N,inside));vec3 trans=exp(-depth*vec3(.51,.205,.155));
   float fold=smoothstep(.86,2.35,flux);
   float reflectedSky=.62+.38*clamp(inside.y,0.,1.);
   vec3 incoming=vec3(.89,1.18,1.26)*reflectedSky*trans*aperture*entering*(.24+2.75*fold);
   result+=rgb*incoming;
 }
 if(tankOn!=0)result=tankMedium(result,pos);''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
