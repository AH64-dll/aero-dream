import sys
from pathlib import Path
p=Path(sys.argv[1])/'source/rattle-port/distribution/resources/shaders/pond-optics.frag';s=p.read_text()
assert s.count('vec3(.48,.153,.097)')==1 and s.count('vec3(.0023,.318,.357)')==1
# Physical attenuation and particulate single scattering depend on material; use the author's
# existing water_color as scattering color (in scene-linear radiance), not a fixed grey lookup.
s=s.replace('vec3(.48,.153,.097)','vec3(.94,.157,.088)').replace('vec3(.0023,.318,.357)','(waterColor*vec3(.20,1.24,1.07))').replace('(.55+.45*direct);\n            float footprintWeight','(.72+.28*direct);\n            float footprintWeight')
p.write_text(s)
