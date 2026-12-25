"""A reusable rear-metallized tinted glass panel (e.g. an architectural aqua-silver mirrored ceiling)."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 m=r/'presentation/src/lib.rt';w=r/'renderer/src/world_gpu.rt'
 replace(m,'Foliage,Pearl,WindBlades}','Foliage,Pearl,WindBlades,CoatedMirror}')
 replace(m,'|Material::OpalGlass)}}','|Material::OpalGlass|Material::CoatedMirror)}}')
 replace(r/'scene/src/document.rt','"frosted-glass"=>Material::FrostedGlass,','"frosted-glass"=>Material::FrostedGlass,"tinted-mirror"=>Material::CoatedMirror,')
 replace(w,'Material::FrostedGlass=>12,','Material::FrostedGlass=>12,Material::CoatedMirror=>13,')
 replace(r/'renderer/src/lib.rt','s.material==Material::LowEGlass ||','matches!(s.material,Material::LowEGlass|Material::CoatedMirror) ||')
 replace(r/'renderer/src/scaling.rt','if nearest_coat && s.material==Material::LowEGlass{','if (nearest_coat && s.material==Material::LowEGlass) || s.material==Material::CoatedMirror{')
 replace(r/'renderer/src/daylight.rt','else{!s.material.is_glass()&&s.material!=Material::Glow}','else{(!s.material.is_glass()||s.material==Material::CoatedMirror)&&s.material!=Material::Glow}')
 replace(w,' if(surfaceKind==12){',''' if(surfaceKind==13){
   // Actual opaque scene color/depth for foreground reflections, backed by an
   // environment captured at the point authored in the room (not a video or sky plate).
   // A mildly brushed rear coating produces a broader lobe; first-surface
   // air/glass Fresnel remains neutral, transmitted/back-reflected light crosses
   // the glass pigment twice. Panel is nontransmissive and writes actual depth.
   vec3 fallback=skyTint;
   if(roomProbeOn!=0){
     vec4 rm=textureLod(reflectedRoom,R,1.1+roughness*4.5);
     fallback=mix(fallback,rm.rgb/max(.001,rm.a),rm.a);
   }
   vec3 rcol=glassReflect(R,normal,fallback);
   if(roughness>.05){
      vec3 tx=normalize(cross(abs(R.y)<.95?vec3(0,1,0):vec3(1,0,0),R));
      vec3 ty=cross(R,tx);float sig=.010+.095*roughness*roughness;
      rcol=.44*rcol+.14*(glassReflect(normalize(R+sig*tx),normal,fallback)+glassReflect(normalize(R-sig*tx),normal,fallback)+glassReflect(normalize(R+sig*ty),normal,fallback)+glassReflect(normalize(R-sig*ty),normal,fallback));
   }
   vec3 pigment=clamp(sqrt(max(rgb,vec3(.0001))),vec3(.05),vec3(1.));
   vec3 Tl=exp(-(vec3(1.)-pigment)*vec3(.91,.70,.59)/max(.64,nv));
   vec3 reflectedLight=pow(max(rcol,0.),vec3(2.2));
   float F=.043+.957*pow(1.-nv,5.);
   vec3 enamel=pigment*vec3(.19,.27,.28)+sqrt(max(ambient,0.))*.13;
   vec3 back=mix(enamel,reflectedLight,.66)*Tl*Tl;
   vec3 outgoing=mix(back,reflectedLight,F);
   return vec4(pow(max(outgoing,0.),vec3(.45455)),1.);
 }
 if(surfaceKind==12){''')
 replace(w,'if(surfaceKind==3 || surfaceKind==7 || surfaceKind==8 || surfaceKind==12){','if(surfaceKind==3 || surfaceKind==7 || surfaceKind==8 || surfaceKind==12 || surfaceKind==13){')
 replace(w,' if(filmGlass!=0){dst=shadeGlass(rgb,V,N);return;}',''' if(filmGlass!=0){dst=shadeGlass(rgb,V,N);return;}
 if(surfaceKind==13){
  // Cubemap pass has no recursive reflection input. Paint its backing, never
  // an unbounded recursive view or fictitious transmission through a solid mirror.
  dst=vec4(clamp(sqrt(max(rgb,0.))*.49+.09,0.,1.),1.);return;
 }''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
