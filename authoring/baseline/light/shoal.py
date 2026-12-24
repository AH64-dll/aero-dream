"""Install an optional shallow, diffuse pond optical transport. Does not modify existing named spectra."""
from pathlib import Path
def replace(p,a,b):
 s=p.read_text()
 if b in s:return
 if s.count(a)!=1:raise ValueError((p,str(a)[:55],s.count(a)))
 p.write_text(s.replace(a,b))
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 replace(r/'scene/src/document.rt','Some("marine")=>5,','Some("marine")=>5,Some("diffuse-pond")=>6,')
 replace(r/'renderer/src/sky.rt','self.p.integer("spectrum",i32::from(spectrum));','self.p.integer("spectrum",i32::from(if spectrum==6{2}else{spectrum}));self.p.integer("shoalTransport",i32::from(spectrum==6));')
 for q in [r/'distribution/resources/shaders/pond-optics.frag',p/'resources/shaders/pond-optics.frag']:
  if not q.is_file():continue
  replace(q,'uniform int spectrum;uniform sampler2D waterBank;','uniform int spectrum;uniform int shoalTransport;uniform sampler2D waterBank;')
  # Retain exactly the separate actor-driven physical field. Only the background dynamic
  # spectrum is softened; an explicitly authored diffuser does not cancel moving-object wakes.
  replace(q,'         sx=mix(sx,-wv.x*w,coarse*.87);sz=mix(sz,-wv.y*w,coarse*.87);','''         sx=mix(sx,-wv.x*w,coarse*.87);sz=mix(sz,-wv.y*w,coarse*.87);
         if(shoalTransport!=0){sx*=.51;sz*=.51;}''')
  old='          vec3 shoulder=vec3(.82)'
  new='''          if(shoalTransport!=0){
            // Resolve a finite-radius diffuse source in a lightly scattering water column.
            // Evaluate the spatially and temporally advected photon bank at the refraction
            // receiver, integrating separate oriented bundles rather than drawing wave lines.
            // This is not an extra surface: live moving-object field + exact submerged depths,
            // diffuse bed color, SSP visibility, dynamic shadows and optical path survive.
            vec2 p=bedPos-wakeJ.xy;
            mat2 rot=mat2(.62,-.7846,.7846,.62);
            float f1=bankResult(p*1.58,seconds*.93).z;
            float f2=bankResult(rot*p*1.97+vec2(.29,.62),seconds*1.13+.36).z;
            float f3=bankResult(p*.68+vec2(-.48,.64),seconds*.71).z;
            float crossFocus=smoothstep(.77,1.44,f1)*smoothstep(.77,1.38,f2)*wakeJ.z;
            float packet=smoothstep(.73,1.56,f3);
            float softCaustic=(.12+.88*crossFocus)*(.09+.91*packet);
            // Separate anisotropic extinction from the inscatter color. Colored bed, rocks 
            // and fish retain contrast at shallow depths; no radiance crosses a dry silhouette.
            vec3 trans=exp(-dpath*vec3(1.43,.69,.43));
            float diffuseAccess=(.37+.63*sqrt(direct))*(1.-.86*envOcc);
            vec3 amb=(waterColor*vec3(.47,.95,.93))*(.45+.55*poolLight.y)*diffuseAccess;
            vec3 directBed=diffuse*(.56*diffuseAccess+.44*shaft);
            vec3 forwardScatter=vec3(.67,.95,1.)*poolLight.x*shaft*softCaustic
                               *(.11+.89*bedFrac)*(.65+.35*bedBounce)*1.65;
            radiance=directBed*trans+amb*(1.-trans)+forwardScatter;
          }
          vec3 shoulder=vec3(.82)'''
  replace(q,old,new)
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
