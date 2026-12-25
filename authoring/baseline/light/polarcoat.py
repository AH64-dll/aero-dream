from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port'if(p/'source/rattle-port').exists()else p;w=r/'renderer/src/world_gpu.rt'
 replace(w,'vec3 T=exp(-(.06+(vec3(1.)-pigment)*vec3(.53,.34,.21))*path);','vec3 T=exp(-(vec3(.10,.045,.012)+(vec3(1.)-pigment)*vec3(.99,.47,.20))*path);')
 replace(w,'vec3 veil=diffuseSky*vec3(.83,.91,1.0);','''// Shorter wavelengths scatter more strongly through tiny lamination inclusions;
   // the actual scene sky and incoming reflected field set the energy, not a fixed display color.
   float dayEnergy=dot(diffuseSky,vec3(.18,.53,.29));
   vec3 veil=diffuseSky*vec3(.48,.97,1.34)+dayEnergy*vec3(.006,.12,.33);''')
 replace(w,'float F=.21+.79*pow(1.-nv,4.2); vec3 outL=mix(substrate,encare,F);','vec3 F=mix(vec3(.15,.23,.45),vec3(1.),pow(1.-nv,4.2)); vec3 outL=mix(substrate,encare,F);')
 replace(w,'outL+=vec3(1.,.995,.98)*vis*(2.05*pow(angular,185.)+.39*pow(angular,40.));','''// A covered daylight aperture is a finite second source. Keep direct sun separate,
   // attenuate its punctual component by the conditional glazing and geometric occlusion.
   float apertureTrans=roomProbeOn!=0?.16:1.;
   outL+=vec3(1.,.995,.98)*vis*apertureTrans*(1.25*pow(angular,185.)+.23*pow(angular,40.));''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
