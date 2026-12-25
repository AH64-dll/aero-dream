import sys;sys.argv=['x','trial','/tmp/aero-b17-actors/proof/e.json'];exec(open('kit/evidence.py').read().split("res={'ticks_per_shot'")[0]);d=json.load(open('trial/01.json'));by={o['id']:o for o in d['objects']};cam=d['camera'];e=np.array(cam['eye']);fw=(np.array(cam['target'])-e);fw/=np.linalg.norm(fw);r=np.cross(fw,[0,1,0]);r/=np.linalg.norm(r);up=np.cross(r,fw);lens=math.tan(math.radians(cam['fov']*.5));pr=lambda p:np.round([.5+.5*(p-e)@r/((p-e)@fw*lens),.5-.5*(p-e)@up/((p-e)@fw*lens)],3)
for id in ['fridge-coin','fridge-screen','fridge-return']:
 o=by[id];print(id,pr(o['position']),o['position'])
for t in [8,76,132]:
 for id in ['hero-paw-0','hero-paw-2']:
  o=by[id];b,q=world(o,by,t);p=b+q.apply([.310,0,0]);print(t,id,'root',np.round(b,3),pr(b),'tip',np.round(p,3),pr(p),'dist to coin',round(np.linalg.norm(p-by['fridge-coin']['position']),3))
