"""Tiny raised anatomical eyelids and nail shells on the original 3D scan, no sprites.
Generator operates in actual GLB/rest coordinates and stores ordinary editable scene animation.
"""
import numpy as np, math
def append(d,a,A):
 sc=A.Scene(d);ts=[0,23,47,71,93,113,132,150]
 K=.54;s=.95
 for it in a['eyelids']:
  cen,rawN=map(np.array,[it['center'],it['normal']]);n=rawN/np.linalg.norm(rawN);u=np.cross([0,1,0],n);u/=np.linalg.norm(u);v=np.cross(n,u)
  m=A.Mesh();rows=[];N=12;R=6
  for i,t in enumerate(np.linspace(-.998,.998,N+1)):
   a0=max(0,1.-t*t)**.5;rr=[]
   for j,g in enumerate(np.linspace(0,1,R+1)):
    phi=np.deg2rad(37+g*79);p=K*(u*t*.028+a0*(v*.020*np.sin(phi)+n*(.014*np.cos(phi)+.0035))) 
    normal=a0*v*.7*np.sin(phi)+n*np.cos(phi)+u*t*.46;edge=np.clip(g/.26,0,1)
    col=A.mix((44,38,32),(173,121,62),edge);rr.append(m.pt(p,A.unit(normal),col))
   if rows:
    for j in range(1,R+1):m.tri(rows[-1][j-1],rr[j-1],rr[j]);m.tri(rows[-1][j-1],rr[j],rows[-1][j])
   rows.append(rr)
  mid='hero-natural-lid-'+it['side'];sc.mesh(mid,m);angles=[-8,-7,4,50,76,82,64,10]
  q=sc.place(mid,mid,((cen-np.array([.354,.218,0]))*K*s).tolist(),s,A.ID,'hero-shiba-neck',A.rotations(ts,lambda i,t:A.axis(u,angles[i])));q['surface_roughness']=.88
 m=A.Mesh()
 for tag,items in a['nails'].items():
  for data in items:
   pos,dv,rad=data;p=np.array(pos,dtype=float);f=np.array(dv,dtype=float);k=.85 if 'hind' in tag else .76
   ctr=p.copy();ctr[1]+=.005
   # Keratin tips follow the real distal-pad axis of each deformed foot.
   p0=ctr-.019*k*f;p1=ctr+.010*k*f;p2=ctr+.022*k*f;p2[1]-=.009*k
   r=np.clip(rad,.009,.016)*k
   m.tube([(*p0*K,r*K,r*K*.75),(*p1*K,r*.72*K,r*.64*K),(*p2*K,r*.25*K,r*.25*K)],(103,90,68),7)
 mid='hero-keratin-toes';sc.mesh(mid,m);sc.place(mid,mid,[0,0,0],s,A.ID,'hero-shiba')['surface_roughness']=.79
 A.compact(d)
