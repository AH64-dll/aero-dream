"""Finite optical source driven by actual sun radiant power and a rough submerged interface."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port'if(p/'source/rattle-port').exists()else p;w=r/'renderer/src/world_gpu.rt'
 replace(w,'exp(-depth*vec3(.51,.205,.155))','exp(-depth*vec3(.32,.173,.128))')
 replace(w,'vec3 incoming=vec3(.89,1.18,1.26)*reflectedSky*trans*aperture*entering*(.24+2.75*fold);','''// Radiant energy is set by the actual daylight field, not a lamp hidden in
   // this object. Spectral absorption through clear water remains stronger for red.
   float dayEnergy=clamp(dot(sun,vec3(.2126,.7152,.0722)),0.,5.);
   float finiteSource=.28+.72*sqrt(clamp(skyDir.y,0.,1.));
   vec3 incoming=vec3(.95,1.12,1.18)*reflectedSky*trans*aperture*entering*(.43+1.90*fold)*dayEnergy*finiteSource;
   // A damp receiver with some polish has a broad first-surface highlight.
   // Matte rock/fabric (roughness near one) does not acquire the same glancing stripe.
   vec3 h=unitOr(inside+V,N);float wet=pow(clamp(dot(N,h),0.,1.),mix(43.,10.,roughness));
   float causticGlint=wet*pow(1.-clamp(roughness,0.,1.),2.)*aperture*entering*dayEnergy*(.045+.52*fold);
   result+=vec3(.88,1.,1.07)*trans*causticGlint;''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
