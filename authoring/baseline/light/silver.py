from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p;w=r/'renderer/src/world_gpu.rt'
 replace(w,'vec3 Tl=exp(-(vec3(1.)-pigment)*vec3(.91,.70,.59)/max(.64,nv));','vec3 Tl=exp(-(vec3(1.)-pigment)*vec3(.41,.27,.21)/max(.74,nv));')
 replace(w,'vec3 enamel=pigment*vec3(.19,.27,.28)+sqrt(max(ambient,0.))*.13;','''// The pale enamel backing receives the authored ambient field and visible
   // finite sources. It is not a self-lit constant: an unlit room stays dark.
   vec3 skyIn=dayOn!=0?daySky:vec3(1.);
   vec3 roomFill=ambient*skyIn*2.45;
   if(dayOn!=0 && stripCount>0)roomFill+=.44*stripLighting(pos,V,normal,vec3(1.),.72,.03);
   if(localLightCount>0)roomFill+=.42*localLighting(pos,V,normal,vec3(1.),.72,.03);
   if(dayOn!=0)roomFill+=.21*sunVisible(pos,normal,sundir)*light(sun,sundir,vec3(1.),V,normal);
   vec3 enamel=mix(pigment,vec3(1.),.20)*clamp(roomFill,0.,1.55);''')
 replace(w,'vec3 back=mix(enamel,reflectedLight,.66)*Tl*Tl;','vec3 back=mix(enamel,reflectedLight,.38)*Tl*Tl;')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
