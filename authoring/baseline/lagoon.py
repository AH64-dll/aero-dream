"""Optional optically shallow coastal shelf with depth-sensitive volumetric water return and capillary glints.
Retains the authored wave spectrum and true in-engine occlusion/refraction. No camera-locked gradients.
"""
from pathlib import Path
import sys
p=Path(sys.argv[1])
def sub(f,a,b):
 f=p/f;s=f.read_text();assert s.count(a)==1,(f,a[:78],s.count(a));f.write_text(s.replace(a,b))
sub('scene/src/document.rt','Some("marine")=>5,','Some("marine")=>5,Some("shelf-lagoon")=>9,')
sub('renderer/src/sky.rt','else if spectrum==8{3}else{spectrum}','else if spectrum==8{3}else if spectrum==9{5}else{spectrum}')
sub('renderer/src/sky.rt','self.p.integer("shoalTransport",','self.p.integer("lagoonOptics",i32::from(spectrum==9));self.p.integer("shoalTransport",')
shader='distribution/resources/shaders/pond-optics.frag'
sub(shader,'uniform int spectrum;','uniform int lagoonOptics;uniform int spectrum;')
sub(shader,'dep=clamp(plane-under.y,.015,2.5);vec2 dim','dep=clamp(plane-under.y,.015,lagoonOptics!=0?16.:2.5);vec2 dim')
sub(shader,'          if(shoalTransport!=0){\n            // Resolve','''          if(lagoonOptics!=0){
            // Shore-bank distance is represented by ACTUAL three-dimensional bathymetric terrain,
            // not a UV mask on the image. Wavelength-selective attenuation of the segment from
            // water surface to receiver allows warm limestone to show in the shallows.
            vec3 dlin=pow(clamp(bedRGB,0.,1.),vec3(2.2));
            vec3 beam=exp(-min(35.,dpath)*vec3(.48,.153,.097));
            vec3 scatter=vec3(.0023,.318,.357)*(.55+.45*direct);
            float footprintWeight=1.-smoothstep(.045,.53,footprint);
            vec3 p1=bankResult(bedPos*.23,seconds*.34),p2=bankResult(bedPos*.46+vec2(1.7,-.4),seconds*.63);
            float crossed=clamp((p1.z-.66)*(p2.z-.55),0.,1.8);
            dlin*=.71+direct*(.39+1.38*footprintWeight*crossed)*exp(-.071*dep);
            radiance=dlin*beam+scatter*(1.-beam);
          }
          if(shoalTransport!=0){
            // Resolve''')
sub(shader,'color=mix(color,sea,distant);','''if(lagoonOptics!=0){
            // Energy in a finite solar lobe is integrated as the capillary field becomes
            // unresolved. At middle distance local facets still glitter, without painting
            // random white pixels into the horizon or borrowing the reference movie.
            vec2 xy=hit.xz;vec2 slope=bankResult(xy*.46,seconds*.72).xy*.26+bankResult(xy*1.72+vec2(.3,.75),seconds*1.17).xy*.14;
            vec3 facet=normalize(n+vec3(-slope.x,0.,-slope.y)),L=normalize(-sunDirectionShadow);
            vec3 halfV=normalize(L+normalize(-d));vec2 targetTilt=halfV.xz/max(.06,halfV.y);
            float var=.08+.065*smoothstep(18.,110.,t);vec2 fTilt=facet.xz/max(.15,facet.y);
            float glint=exp(-dot(fTilt-targetTilt,fTilt-targetTilt)/(2.*var));
            float wavePatch=bankResult(xy*1.35,seconds*1.05).z;
            float speckle=smoothstep(.71,1.48,wavePatch);
            float energy=glint*(.27+.73*speckle)*sunVisible(hit,n,sunDirectionShadow)*(.55+.45*fwMarine(d,facet));
            color=mix(color,vec3(.97,.992,1.),min(.46,.47*energy));
          }
          color=mix(color,sea,distant);'''.replace('fwMarine(d,facet)','pow(1.-clamp(dot(-d,facet),0.,1.),3.)'))
