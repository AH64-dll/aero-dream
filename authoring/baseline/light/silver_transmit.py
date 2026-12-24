from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 m=r/'presentation/src/lib.rt'; w=r/'renderer/src/world_gpu.rt'
 replace(m,'WindBlades,CoatedMirror}','WindBlades,CoatedMirror,SilverGlass}')
 replace(m,'|Material::CoatedMirror)}}','|Material::CoatedMirror|Material::SilverGlass)}}')
 replace(r/'scene/src/document.rt','"tinted-mirror"=>Material::CoatedMirror,','"tinted-mirror"=>Material::CoatedMirror,"silvered-glass"=>Material::SilverGlass,')
 replace(w,'Material::CoatedMirror=>13,','Material::CoatedMirror=>13,Material::SilverGlass=>14,')
 replace(r/'renderer/src/lib.rt','Material::LowEGlass|Material::CoatedMirror) ||','Material::LowEGlass|Material::CoatedMirror|Material::SilverGlass) ||')
 replace(r/'renderer/src/scaling.rt','(nearest_coat && s.material==Material::LowEGlass)','(nearest_coat && matches!(s.material,Material::LowEGlass|Material::SilverGlass))')
 d=r/'renderer/src/daylight.rt';s=d.read_text();s=s.replace('Material::OpalGlass|Material::LowEGlass)','Material::OpalGlass|Material::LowEGlass|Material::SilverGlass)');d.write_text(s)
 replace(w,' if(surfaceKind==13){\n   // Actual',' if(surfaceKind==13 || surfaceKind==14){\n   // Actual')
 replace(w,'|| surfaceKind==12 || surfaceKind==13){','|| surfaceKind==12 || surfaceKind==13 || surfaceKind==14){')
 replace(w,'vec3 outgoing=mix(back,reflectedLight,F);','''if(surfaceKind==14){
     // Forward scatter from the luminous side of a semi-reflective panel. Use the
     // actual behind-pane image and diffuse skylight hemisphere, so an exterior
     // blocked by opaque geometry cannot become a fabricated patch of sky.
     vec2 texel=1./vec2(textureSize(glassScene,0));vec3 trans=behind;float total=1.;
     float drift=3.+roughness*roughness*22.;
     for(int j=0;j<8;j++){float th=(float(j)+.5)*.785398;vec2 q=sampleUV+drift*texel*vec2(cos(th),sin(th));
       if(vzAt(q)>ownZ+.015){trans+=texture(glassScene,q).rgb;total+=1.;}}
     trans=pow(max(trans/total,0.),vec3(2.2));
     float openRay=smoothstep(.90*cameraFarM,.98*cameraFarM,vzAt(sampleUV));
     if(surfaceOn!=0 && openRay>0.){
       vec3 upSky=.40*skySample(vec3(.001,1.,.001),4.)
           +.15*(skySample(normalize(vec3(.87,.5,0.)),4.)+skySample(normalize(vec3(-.87,.5,0.)),4.)
                +skySample(normalize(vec3(0.,.5,.87)),4.)+skySample(normalize(vec3(0.,.5,-.87)),4.));
       trans=mix(trans,pow(max(upSky,0.),vec3(2.2)),openRay*.44);
       // Transmitted daylight around a finite etched aperture. This energy only
       // exists when its exterior sees the actual sun and the background is sky.
       float beam=abs(dot(normal,-sundir))*sunVisible(pos-T*.04,normal,sundir);
       trans+=.60*openRay*sun*beam;
     }
     float Tg=.51*(.65+.35*nv);
     back=mix(back,trans*Tl,Tg);
   }
   vec3 outgoing=mix(back,reflectedLight,F);''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
