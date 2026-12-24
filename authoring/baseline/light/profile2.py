from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 for q in [r/'distribution/resources/shaders/pond-optics.frag',p/'resources/shaders/pond-optics.frag']:
  if not q.is_file():continue
  replace(q,'float range=(j==0?.39:1.05);','float range=shoalTransport!=0?(j==0?.85:2.10):(j==0?.39:1.05);')
  replace(q,'if(height<.035||dist>3.2)continue;','float reach=shoalTransport!=0?5.05:3.2;\n     if(height<.035||dist>reach)continue;')
  replace(q,'smoothstep(.34,3.2,dist)','smoothstep(.34,reach,dist)')
  replace(q,'vec3 trans=exp(-dpath*vec3(1.43,.69,.43));','vec3 trans=exp(-dpath*vec3(1.86,.76,.53));')
  replace(q,'(.37+.63*sqrt(direct))*(1.-.86*envOcc);','(.30+.70*sqrt(direct))*(1.-.91*envOcc);')
  replace(q,'waterColor*vec3(.47,.95,.93)','waterColor*vec3(.36,.78,1.07)')
  replace(q,'(.11+.89*bedFrac)*(.65+.35*bedBounce)*1.65;','(.11+.89*bedFrac)*(.65+.35*bedBounce)*1.08;')
  replace(q,'float softCaustic=(.12+.88*crossFocus)*(.09+.91*packet);','float softCaustic=(.014+.986*crossFocus)*(.03+.97*packet);')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
