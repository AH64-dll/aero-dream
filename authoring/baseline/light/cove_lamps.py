"""Match finite source emitters to the authored twin diffuser geometry instead of floating strip lights.
No-op if original/decorated gallery emitters are not authored; explicitly bounded and opt-in."""
import struct,math
def apply(s, wet=False):
 t={r['id']:r for r in s['templates']};m={r['id']:r for r in s['meshes']}
 obj=next((o for o in s['objects']if o.get('instance')=='geo-lavender-linear-diffusers'),None)
 if not obj:return
 mesh=m.get(t[obj['instance']]['mesh'].split(':',1)[-1]); rg=s['lights']['daylight'].get('strips',[])
 if not mesh or obj['rotation']!=[0.,0.,0.,1.]or len(rg)<7:return
 raw=bytes.fromhex(mesh['v12']);v=[tuple(obj['position'][k]+q*obj['size'][k]/65534 for k,q in enumerate(struct.unpack_from('<3h',raw,i)))for i in range(0,len(raw),12)]
 # Each connected band is a swept diffuser at constant absolute height, two separate six-vertex cross sections.
 if len(v)<24 or len(v)%12 or max(p[1]for p in v)-min(p[1]for p in v)>.15:return
 for k,old in enumerate([4,1]):
  pts=v[k*len(v)//2:(k+1)*len(v)//2]
  a=[round(sum(p[i]for p in pts[:6])/6,3)for i in range(3)];b=[round(sum(p[i]for p in pts[-6:])/6,3)for i in range(3)]
  if math.dist(a,b)<1.:continue
  a[1]-=.04;b[1]-=.04
  rg[old]={'a':a,'b':b,'color':[.86,.77,1.],'radius':.46,'power':4.1,'range':5.8,'facing':[0.,-1.,0.]}
 # Leave the high main indoor skylight and real tank lighting untouched. The former tertiary violet
 # uplight now represents the low-output return from the cove, not another glaring overhead source.
 if rg[5].get('a')==[-2.1,4.18,3.2]:rg[5].update(power=2.1,color=[.86,.78,1.])
 # Warm service sill outside the aquarium; no artificial light through the swimmers.
 fixture={'a':[3.42,.88,3.7],'b':[3.42,.88,-20.0],'radius':.29,'power':7.6,'color':[1.,.82,.55],'range':1.24,'facing':[-.26,-.96,0.]}
 if fixture not in rg and len(rg)<8:rg.append(fixture)
 if wet and 'geo-polished-porcelain' in t:t['geo-polished-porcelain'].update(finish='wet-porcelain',tint_srgb=[198,198,228],surface_roughness=.30)
if __name__=='__main__':
 import sys,json,pathlib
 p=pathlib.Path(sys.argv[1]);s=json.loads(p.read_text());apply(s, '--wet' in sys.argv);p.write_text(json.dumps(s,separators=(',',':')))
