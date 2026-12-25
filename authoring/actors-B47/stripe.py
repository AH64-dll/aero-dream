"""Sculpt a curled spine with natural coat cadence and visible CC0 craniofacial anatomy.
Keep animated reaching limb separate. Both cats share the same original face topology;
each can be toured and inspected from any side. No billboard/decal or screen bitmaps.
"""
import numpy as np,math
def edit(d,A):
 m=next(m for m in d['meshes']if m['id']=='hero-ginger-cc0-curled');o=next(q for q in d['objects'] if q['id']=='hero-vending-tabby')
 raw=np.frombuffer(bytes.fromhex(m['v12']),np.uint8).copy().reshape(-1,12);P=raw[:,:6].copy().view('<i2')/32767.*(o['size'][0]*.5);x,y,z=P.T.copy()
 sm=lambda x:(lambda r:r*r*(3.-2*r))(np.clip(x,0,1))
 # Move the former tucked, sleeping face into the neck/chest's enclosed volume:
 # doing this in bind space preserves closed surfaces and UV lineage for all unobscured fur.
 head=sm((x-.035)/.125);P[:,0]-=head*(x-.059)*.70;P[:,2]-=head*(z-.032)*.80;P[:,1]-=head*(y-.017)*.36
 upper=sm((y+.087)/.115);spine=1.-sm((x-.074)/.112);P[:,1]+=.018*upper*spine
 # Real markings aligned to torso arcs and split over ribs, increasing natural contrast without periodic shader bands.
 bars=np.zeros(len(P));ribs=[(-.32,.023,1.1),(-.267,.010,.9),(-.238,.014,1.12),(-.192,.025,.87),(-.134,.013,1.17),(-.089,.017,.71),(-.038,.012,1.32),(.001,.014,.91),(.069,.017,1.15)]
 for cx,w,v in ribs:
  along=x-cx+v*(z*.24+y*.38)+.011*np.sin(17*z+3.4+1.9*v)+.017*np.sin(24*y+cx*16)
  bars+=np.exp(-.5*(along/w)**2)*(.77+.23*np.cos(z*15+6*v))
 bars=np.clip(bars,0,1)*(.16+.84*np.clip((y+.07)/.09,0,1))*spine
 raw[:,9:]=np.clip(raw[:,9:]*(np.array([1.,.86,.73])[None,:]-bars[:,None]*np.array([.25,.34,.39])[None,:]),0,255).astype(np.uint8)
 raw[:,:6]=np.rint(P/(o['size'][0]*.5)*32767).clip(-32767,32767).astype('<i2').view(np.uint8).reshape(-1,6)
 ix=np.frombuffer(bytes.fromhex(m['i16']),'<u2').reshape(-1,3);N=np.zeros_like(P);cross=np.cross(P[ix[:,1]]-P[ix[:,0]],P[ix[:,2]]-P[ix[:,0]])
 for k in range(3):np.add.at(N,ix[:,k],cross)
 orig=raw[:,6:9].copy().view('i1').astype(float)/127;norm=np.linalg.norm(N,axis=1);N/=np.maximum(norm[:,None],1e-8);N[norm<1e-7]=orig[norm<1e-7];mix=orig+head[:,None]*(N-orig);mix/=np.maximum(1.e-6,np.linalg.norm(mix,axis=1)[:,None]);raw[:,6:9]=np.rint(mix*127).astype('i1').view('u1');m['v12']=raw.tobytes().hex()
 # Repose the originally alert CC0 American Shorthair skull, down and away toward the gray
 # cat rather than deep into its own shoulder. Correct depth and shoulder partly cover nape.
 origH=next(x for x in d['objects']if x['id']=='hero-reacher-head');sz=o['size'][0]
 head=dict(id='hero-tabby-watch',parent=o['id'],mesh=origH['mesh'],size=[round(.74*s,5)for s in origH['size']],position=[.245,-.045,.110],rotation=A.rd(A.qmul(A.yaw(18),A.pitch(-52)),6),material='pearl',finish='matte',surface_roughness=.90,tint_srgb=[224,141,78])
 k=[0,44,78,102,127,150];turn=[-2,0,-5,-7,-1,3];head['animation']=A.rotations(k,lambda i,t:A.qmul(A.yaw(turn[i]),A.pitch([1,-1,-3,-7,-9,-6][i])))
 d['objects'].append(head)
