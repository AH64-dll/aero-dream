"""Opt-in polar architectural laminate: relative diffuse transmission, directional physical reflections and finite luminous source highlights, no synthetic sphere/sky painted onto it."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists()else p
 m=r/'presentation/src/lib.rt';w=r/'renderer/src/world_gpu.rt'
 replace(m,'SilverGlass,WetPorcelain}','SilverGlass,WetPorcelain,LaminatedGlazing}')
 replace(m,'|Material::SilverGlass)}}','|Material::SilverGlass|Material::LaminatedGlazing)}}')
 replace(r/'scene/src/document.rt','"wet-porcelain"=>Material::WetPorcelain,','"wet-porcelain"=>Material::WetPorcelain,"laminated-glass"=>Material::LaminatedGlazing,')
 replace(w,'Material::SilverGlass=>14,','Material::SilverGlass=>14,Material::LaminatedGlazing=>16,')
 for f in [r/'renderer/src/scaling.rt',r/'renderer/src/daylight.rt',r/'renderer/src/lib.rt']:
  s=f.read_text()
  if '|Material::LaminatedGlazing)' not in s:s=s.replace('|Material::SilverGlass)','|Material::SilverGlass|Material::LaminatedGlazing)');f.write_text(s)
 replace(w,'|| surfaceKind==13 || surfaceKind==14){','|| surfaceKind==13 || surfaceKind==14 || surfaceKind==16){')
 replace(w,' if(surfaceKind==7 || surfaceKind==8){',''' if(surfaceKind==16){
   // Tint in structural optical depth rather than painting a cobalt opaque coat.
   vec3 pigment=pow(clamp(rgb,vec3(.002),vec3(1.)),vec3(.4545));
   float path=1./max(.30,nv);
   vec3 T=exp(-(.06+(vec3(1.)-pigment)*vec3(.53,.34,.21))*path);
   // Rough plates transmit an attenuated cone, sampling only the actual far side.
   vec2 delta=1./vec2(textureSize(glassScene,0));vec3 transmitted=vec3(0.);float sw=0.;
   for(int i=0;i<8;i++){
     float ph=.785398*(float(i)+.5);vec2 uv0=sampleUV+delta*(1.+roughness*roughness*10.)*vec2(cos(ph),sin(ph));
     if(vzAt(uv0)>ownZ+.015){transmitted+=pow(max(texture(glassScene,uv0).rgb,0.),vec3(2.2));sw+=1.;}
   }
   transmitted=sw>0.?transmitted/sw:pow(max(behind,0.),vec3(2.2));
   // Prefilter the real architectural probe; retain angular daylight glazing between its structural elements.
   vec3 env=skyTint;float rr=clamp(roughness,0.,1.);
   if(roomProbeOn!=0){
     vec4 room=textureLod(reflectedRoom,R,.7+rr*2.45);
     env=room.rgb+(1.-room.a)*skyTint;
   }else env=glassReflect(R,normal,skyTint);
   vec3 encare=pow(max(env,0.),vec3(2.2));
   vec3 diffuseSky=surfaceOn!=0?pow(max(skySample(unitOr(normal*.42+vec3(0.,.68,0.),normal),3.2),0.),vec3(2.2)):ambient;
   // Fine mineral inclusions in the lamina scatter a small part of real incident sky toward view.
   vec3 veil=diffuseSky*vec3(.83,.91,1.0);
   vec3 substrate=transmitted*T+veil*(vec3(1.)-T);
   float F=.21+.79*pow(1.-nv,4.2); vec3 outL=mix(substrate,encare,F);
   vec3 reflectedSun=unitOr(-sundir,normal);float angular=clamp(dot(R,reflectedSun),0.,1.);
   float vis=sunVisible(pos,normal,sundir);
   outL+=vec3(1.,.995,.98)*vis*(2.05*pow(angular,185.)+.39*pow(angular,40.));
   // Finite actual light sources. Sharp dielectric core and wider polished shoulder.
   for(int j=0;j<min(localLightCount,4);j++){
     vec3 to=localPosition[j]-pos;float d=length(to),range=localParams[j].x;if(d<.03||d>=range)continue;
     float radius=clamp(localParams[j].z/d,.009,.35),edge=max(0.,length(R-to/d)-radius);
     float blur=.018+rr*.08,atten=pow(max(0.,1.-d*d/(range*range)),2.);
     outL+=localColor[j]*localParams[j].y*atten*(.65*exp(-.5*edge*edge/(blur*blur))+.12*exp(-.5*edge*edge/((blur+.08)*(blur+.08))));
   }
   return vec4(pow(clamp(outL,0.,1.),vec3(.45455)),.985);
 }
 if(surfaceKind==7 || surfaceKind==8){''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
