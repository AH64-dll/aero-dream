"""Spatially integrate bounded gallery water in-scattering from a submerged subject to observer.
No post grade, billboard, source imagery or global intensity change. Opt-in with gallery spectrum."""
from shoal import replace
from pathlib import Path
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists()else p; f=r/'renderer/src/world_gpu.rt'
 needle='vec3 m;float dist=mediumLength(p,m);if(dist<.012)return rgb;'
 replace(f, needle,needle+"""
 if(incidentWater!=0){
   // A midpoint approximation loses the shallow, sunlit end of an oblique path.
   // Composite from the remote surface towards the camera in four finite segments.
   // Integrating source and extinction separately preserves silhouettes near the glass.
   float stepM=dist*.25;vec3 back=p-eye;back=back/max(.00001,length(back));
   vec3 radiance=rgb;
   for(int i=0;i<4;i++){
     vec3 samplePos=m+back*(dist*.5-(float(i)+.5)*stepM);
     float h=clamp((samplePos.y-tankMin.y)/max(.1,tankMax.y-tankMin.y),0.,1.);
     float depth=max(0.,tankMax.y-samplePos.y);
     vec3 ext=vec3(.70,.228,.235)*mix(.81,1.1,h);
     vec3 trans=exp(-ext*stepM);
     float downwell=exp(-.72*depth);
     vec3 source=vec3(.0003,.212,.67)+vec3(.0005,1.71,3.72)*downwell;
     // Caustic and white light are concentrated at the top actual caustic volume.
     // The subsurface area remains saturated cyan rather than changing tint globally.
     float web=tankWeb((samplePos.xz+depth*vec2(.21,-.31))*.270,storyTime*3.9);
     float crest=exp(-3.6*depth)*(.33+.67*smoothstep(.63,2.0,web));
     source+=vec3(1.98,1.92,1.67)*crest;
     source*=1.+.15*downwell*(min(web,2.5)-.70);
     radiance=radiance*trans+source*(1.-trans);
   }
   return radiance;
 }""")
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
