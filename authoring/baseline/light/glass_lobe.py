"""Curved, drawn architectural glass has weaker roughness along the draw direction than across it.
World-surface axial broadening affects only the response to actual finite lights."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port'if(p/'source/rattle-port').exists()else p;w=r/'renderer/src/world_gpu.rt'
 replace(w,'float radius=clamp(localParams[j].z/d,.009,.35),edge=max(0.,length(R-to/d)-radius);','''float radius=clamp(localParams[j].z/d,.009,.35);
     vec3 U=unitOr(cross(R,vec3(0.,1.,0.)),vec3(1.,0.,0.)),J=cross(U,R);
     vec3 deltaDir=R-to/d;
     // Sag-formed laminated glazing: broader vertical scattering lobe than horizontal,
     // with a finite light source, bright physical core and a larger forward-scattered tail.
     float tang=dot(deltaDir,U),bitang=dot(deltaDir,J);
     float cos2=dot(deltaDir,R);float spread=length(vec3(tang*1.15,bitang*.63,cos2));
     float edge=max(0.,spread-radius);''')
 replace(w,'*(.65*exp(-.5*edge*edge/(blur*blur))+.12*exp(-.5*edge*edge/((blur+.08)*(blur+.08))));','*(.62*exp(-.5*edge*edge/(blur*blur))+.20*exp(-.5*edge*edge/((blur+.12)*(blur+.12))));')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
