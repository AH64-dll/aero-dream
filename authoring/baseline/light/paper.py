"""Two-sided diffuse transmission for single-sheet paper screens, e.g. shoji. Opaque depth with sub-surface diffuse response, no display overlay."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port'if(p/'source/rattle-port').exists()else p;m=r/'presentation/src/lib.rt';w=r/'renderer/src/world_gpu.rt'
 replace(m,'WetPorcelain,LaminatedGlazing}','WetPorcelain,LaminatedGlazing,PaperScreen}')
 replace(r/'scene/src/document.rt','"laminated-glass"=>Material::LaminatedGlazing,','"laminated-glass"=>Material::LaminatedGlazing,"paper-screen"=>Material::PaperScreen,')
 replace(w,'Material::LaminatedGlazing=>16,','Material::LaminatedGlazing=>16,Material::PaperScreen=>17,')
 replace(w,'if(withRim!=0)result+=light(rim,rimdir,rgb,V,N);','''if(surfaceKind==17){
  // Thin, opaque-fiber paper: reflect front incident light; a bounded part of light
  // arriving on the back is diffusely transmitted. Wood, people and objects still occlude it.
  vec3 n=normalize(gl_FrontFacing?nor:-nor);
  vec3 base=result;
  float nv=.60+.40*clamp(abs(dot(V,n)),0.,1.);
  vec3 incident=vec3(0.);
  for(int k=0;k<min(localLightCount,4);k++){
    vec3 d=localPosition[k]-pos;float len=length(d),reach=localParams[k].x;
    if(len<.03||len>=reach)continue;
    float back=max(0.,dot(-n,d/len));float attenuation=pow(1.-len*len/(reach*reach),2.)/(1.+.48*len*len);
    incident+=localColor[k]*localParams[k].y*attenuation*back;
  }
  if(stripCount>0)incident+=stripLighting(pos,V,-n,vec3(1.),1.,0.);
  // For direct solar visibility sample the backside just outside this thin surface.
  if(dayOn!=0)incident+=sun*.37*max(0.,dot(-n,-sundir))*sunVisible(pos-n*.026,-n,sundir);
  result=base+sqrt(clamp(rgb,0.,1.))*incident*vec3(.68,.65,.60)*nv;
 }
 if(withRim!=0)result+=light(rim,rimdir,rgb,V,N);''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
