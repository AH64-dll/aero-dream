from pathlib import Path
import sys
p=Path(sys.argv[1])/'source/rattle-port/distribution/resources/shaders/pond-optics.frag';s=p.read_text()
# At shallow incidence the direct-white bed previously dominated. A two-hundred-metre tropical
# harbor contains colored water not clear window glass. Use two-way travel, give red a shorter
# e-folding length, and integrate blue particulate inscatter. Under real nearby shallows the
# actual seabed still contributes unresolved sun flecks instead of the whole bay turning white.
a='vec3 beam=exp(-min(35.,dpath)*vec3(.94,.157,.088));';assert s.count(a)==1
s=s.replace(a,'vec3 beam=exp(-min(35.,dpath+dep/max(.30,abs(sunDirectionShadow.y)))*vec3(2.55,.52,.34));')
s=s.replace('vec3 scatter=(waterColor*vec3(.20,1.24,1.07))*(.72+.28*direct);','vec3 scatter=(waterColor*vec3(.04,1.30,1.32))*(.67+.33*sqrt(direct));')
s=s.replace('radiance=dlin*beam+scatter*(1.-beam);','''// Turbidity yields a predominantly saturated out-scattering path away from shore.
            // Integrate the actual initial solution in long deep paths; chromatic bed detail and
            // unresolved glints survive in the other component, especially on the shallow shelf.
            vec3 localWater=dlin*beam+scatter*(1.-beam);
            radiance=mix(radiance,localWater,.53+.23*exp(-dep));''');p.write_text(s)
