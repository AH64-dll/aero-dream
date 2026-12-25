from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 replace(r/'scene/src/document.rt','Some("diffuse-pool")=>7,','Some("diffuse-pool")=>7,Some("diffuse-gallery")=>8,')
 replace(r/'renderer/src/sky.rt','else if spectrum==7{4}else{spectrum}','else if spectrum==7{4}else if spectrum==8{3}else{spectrum}')
 replace(r/'renderer/src/sky.rt','i32::from(spectrum==6||spectrum==7)','i32::from(spectrum>=6&&spectrum<=8)')
 for q in [r/'distribution/resources/shaders/pond-optics.frag',p/'resources/shaders/pond-optics.frag']:
  if not q.is_file():continue
  replace(q,'float diffuseAccess=(.30+.70*sqrt(direct))*(1.-.91*envOcc);','''// Approximate the larger angular source of the diffuse sky and the
            // refraction through the finite liquid depth at a shadow edge. Depth map,
            // world-space receiver coordinates and metres: changing sun/geometry moves it.
            float radius=.11+.30*dep;
            vec3 recv=vec3(bedPos.x,plane-dep,bedPos.y);float gvis=0.;
            for(int j=0;j<4;j++){
              vec2 off=vec2((j&1)==0?-.83:.83,(j&2)==0?-.56:.56)*radius;
              gvis+=sunVisible(recv+vec3(off.x,0.,off.y),vec3(0.,1.,0.),sunDirectionShadow)*.25;
            }
            float broad=dayOn!=0&&dayParams.x>.01?clamp((gvis-1.+dayParams.x)/dayParams.x,0.,1.):1.;
            shaft=mix(shaft,clamp(broad*(1.-.3*envOcc)+area*.52,0.,1.16),.70);
            float diffuseAccess=(.30+.70*sqrt(broad))*(1.-.91*envOcc);''')
  replace(q,'radiance=directBed*trans+amb*(1.-trans)+forwardScatter+skyScatter;','''vec3 skyShade=poolLight.y*vec3(.004,.20,.16)*(.46+.54*crossFocus)
                         *bedFrac*(1.-smoothstep(.06,.82,shaft))*(1.-.83*envOcc);
            radiance=directBed*trans+amb*(1.-trans)+forwardScatter+skyScatter+skyShade;''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
