from pathlib import Path
import sys,json,copy
from direct_bake import load
w=Path(sys.argv[1]);d0=json.loads((w/'freeze-r5/scenes/02.json').read_bytes())
def box(id,pos,size):return dict(id=id,mesh='bevel',material='white',finish='matte',position=pos,size=size,rotation=[0,0,0,1])
d={k:d0[k] for k in ('format','version')};d.update(id='finite-daylight-gate',camera={'eye':[0.,1.5,5.],'target':[0.,1.5,0.],'fov':24,'far_m':60},environment={'sky':[.03,.03,.03]},templates=[],objects=[box('receiver',[0,1.5,0],[1.35,1.5,.10]),box('offscreen-blocker',[2.14,1.6,1.8],[.46,3.,2.7])],meshes=[],lights={'sun_direction':[0.,-1.,.05],'sun_color':[255,255,255],'sun_intensity':0.,'ambient_color':[35,35,35],'ambient_intensity':.17,'exposure':1.15,'local_lights':[{'position':[4.2,1.77,3.8],'color':[1.,.78,.55],'radius':11.,'power':8.,'softness':.20}]})
root=w/'finite-fixture-b';helper=w/'working/tools/lightbake/direct_visibility';empty=copy.deepcopy(d);empty['objects']=empty['objects'][:1]
solid=copy.deepcopy(d);r=load(solid,helper,[-1.2,.2,-.10,1.2,2.8,1.2]);print('closed',r);r=load(empty,helper,[-1.2,.2,-.10,1.2,2.8,1.2]);print('open',r);
allopen=copy.deepcopy(solid);allopen['lights']['direct_visibility']['transport']='ff'*(960*12);stale=copy.deepcopy(solid);stale['lights']['direct_visibility']['binding']='0000000000000000'
for name,doc in [('solid',solid),('empty',empty),('disabled',d),('stale',stale),('allopen',allopen)]:(root/name/'02.json').write_text(json.dumps(doc,separators=(',',':')))
