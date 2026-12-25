"""Construct distinct marina settlement landmarks, hedged promenades and low pearl cupolas as true game meshes."""
from geom49 import *
import numpy as np
from tea_room import ground_triangles,hit
def vessel(style):
 # Local dimensions are metres as fractions of total footprint/height. Curved profiles include
 # deep portico entrances, window insets, and non-flat cupolas; no photographic billboard.
 m=Mesh();fac=[1,1.02,.97,1][style]
 prof=[
 [(0,.46),(.025,.49),(.050,.482),(.07,.469),(.48,.462),(.68,.455),(.76,.448),(.77,.436),(.86,.419),(.91,.377),(.95,.294),(.978,.202),(.995,.075),(1,.012)],
 [(0,.47),(.026,.49),(.05,.464),(.42,.454),(.57,.452),(.65,.445),(.69,.405),(.70,.384),(.735,.384),(.80,.410),(.85,.378),(.90,.325),(.958,.22),(.995,.08),(1,.012)],
 [(0,.43),(.035,.482),(.064,.483),(.096,.458),(.53,.453),(.61,.462),(.66,.448),(.68,.351),(.72,.35),(.73,.34),(.83,.326),(.862,.29),(.92,.235),(.97,.15),(1,.012)],
 [(0,.435),(.03,.471),(.068,.455),(.40,.43),(.55,.433),(.61,.478),(.67,.458),(.68,.347),(.705,.327),(.77,.316),(.84,.266),(.90,.237),(.965,.13),(1,.012)]][style]
 def pt(u,r,h):
  a=2*pi*u;pw=[1.0,.91,.77,.69][style];c=cos(a);s=sin(a);return(r*math.copysign(abs(c)**pw,c),h,r*math.copysign(abs(s)**pw,s))
 prof=[q for i,q in enumerate(prof)if i not in (1,4)];rows=[];rings=16
 for k,(h,r)in enumerate(prof):
  row=[];tb=prof[max(0,k-1)];ta=prof[min(len(prof)-1,k+1)];col=(251,249,243)
  if style==1 and h>.813:col=(164,215,201)
  if style==3 and .54<h<.66:col=(226,232,229)
  for j in range(rings):
   u=j/rings;p=pt(u,r,h);du=sub(pt(u+.001,r,h),pt(u-.001,r,h));dh=sub(pt(u,ta[1],ta[0]),pt(u,tb[1],tb[0]));n=unit(cross(dh,du));row.append(m.v(p,n,mul(col,.988+.011*cos(2*pi*u-.85))))
  rows.append(row)
 for k in range(len(rows)-1):
  for j in range(rings):i=(j+1)%rings;m.quad(rows[k][j],rows[k+1][j],rows[k+1][i],rows[k][i])
 def radius(h):
  for (ya,ra),(yb,rb)in zip(prof,prof[1:]):
   if ya<=h<=yb:return ra+(rb-ra)*(h-ya)/(yb-ya)
  return prof[-1][1]
 # Actual recessed-looking narrow doors/individual bay openings; no stack of dark continuous stripes.
 starts={0:[.09,.30,.50],1:[.16,.43],2:[.10,.36],3:[.17,.39]}[style]
 for iz,h in enumerate(starts):
  for j in range(8):
   if (j+iz+style)%4==0:continue
   u=(j+.028*iz)/8;ww=[.009,.010,.013,.009][style];bot=h;top=h+.054
   rr=radius(h)+.007;pts=[pt(u-ww*.70,rr,bot),pt(u+ww*.70,rr,bot),pt(u+ww,rr,top-.010),pt(u+ww*.57,rr,top),pt(u-ww*.58,rr,top),pt(u-ww,rr,top-.010)]
   m.face(*pts,c=(159,185,195)if iz%2 else(170,195,202))
 # One art-deco entry at sidewalk with projecting ivory lintel / real shadow and dress beads.
 for side in [0,.5]: 
  u=side+.22;rad=radius(.054)+.009;pts=[pt(u-.021,rad,.013),pt(u+.021,rad,.013),pt(u+.018,rad,.117),pt(u,rad,.13),pt(u-.018,rad,.117)]
  m.face(*pts,c=(156,174,175))
 return m
def do(b):
 d=b.d;R=random.Random(84631);templates={}
 for k in range(4):
  name='shore-residence-'+str(k);b.mesh(name,vessel(k),'pearl','matte');t=next(t for t in d['templates']if t['id']=='geo-'+name);t.update(tint_srgb=[255,254,252],surface_roughness=.42 if k!=1 else .34)
 # Replace especially the busy industrial striped solarium kit, not just smaller background blocks.
 original=[o for o in d['objects']if o.get('instance')=='geo-harbor-solarium'];d['objects']=[o for o in d['objects']if o not in original]
 for n,o in enumerate(original):
  x,y,z=o['position'];sx,sy,sz=o['size'];u,v,D=projected(b,o['position']);base=y-sy*.49
  style=[0,1,0,2,0,3,3,0,2,3,1][n%11];sx*=[1.32,1.45,1.32,1.16,1.09,1.27,1.14,1.63,1.55,1.75,1.71][n%11];sz*=1.32
  if u<.29:sy*=.96
  b.put('shore-residence-'+str(style),(x,base,z),(sx,sy,sz),.17*n,id=o['id'])
 # Hero pearl silos close to the front of each district differ markedly in height/section from rear skyline.
 # Derive each foot by real ray intersection against the existing sculpted island so no building floats at sea.
 geo=[o for o in d['objects']if o.get('instance','').startswith('geo-strait-landmass-')];Ts=np.concatenate([ground_triangles(d,o['id'])for o in geo])
 def ground(u,v):
  p=hit(b,Ts,u,v)
  return p if p and math.dist(p,b.d['camera']['eye'])<117 else None
 extra=[(.110,.595,.478,.062,0),(.158,.588,.522,.041,0),(.183,.557,.468,.024,2),(.192,.531,.422,.018,3),(.250,.502,.417,.027,0),(.063,.577,.492,.029,2),(.237,.568,.503,.018,0),(.307,.569,.527,.029,0),(.645,.665,.612,.041,2),(.698,.664,.607,.037,3),(.757,.685,.609,.057,0),(.785,.690,.614,.062,0),(.957,.648,.569,.066,3),(.903,.648,.598,.037,0)]
 new=[]
 for j,(u,v,top,w,style)in enumerate(extra):
  p=ground(u,v)
  if not p:continue
  x,y,z=p;D=projected(b,p)[2];width=w*2*D*.60;height=(v-top)*2*D*.604
  if height<.4:continue
  b.put('shore-residence-'+str(style),(x,y-.08,z),(width,height,width*(.75+.19*R.random())),R.random()*pi/2,id='pearl-quarter-%02d'%j);new.append((u,v))
 # Keep red roofs punctuated by *one* stronger architectural accent per city, instead of matching toy
 # groups spaced every few metres. Lower, offset and shrink lesser lanterns, retain historic centers.
 pp=[o for o in d['objects']if o.get('instance')=='geo-strait-pagoda'];priorities=[min(pp,key=lambda o:abs(projected(b,o['position'])[0]-.283)),min(pp,key=lambda o:abs(projected(b,o['position'])[0]-.90))]
 for o in pp:
  if o in priorities:continue
  yn=o['position'][1]-.48*o['size'][1];f=.52 if projected(b,o['position'])[0]<.49 else .61;o['size']=[o['size'][0]*(.83+.14*R.random()),o['size'][1]*f,o['size'][2]*.83];o['position'][1]=yn+.48*o['size'][1]
 # Mixed low dimensional shrub masses/pocket gardens. Grow them on the actual land surfaces, not
 # where a projected label or cheap 2D patch would hide a harbor. Static, low-priority collision.
 trees=Mesh();colors=[(61,104,50),(64,111,63),(75,125,54),(78,122,65),(53,97,59),(88,132,66)]
 # Five crowns are authored as a genuine volumetric asset cluster and then instanced. Reuse
 # replaces existing scattered one-leaf dot rows rather than wasting 12k indices or 55 extra objects.
 for j0,(X,Z,S,Hi) in enumerate([(-.68,.10,.65,.72),(-.20,-.13,.83,1.10),(.49,.04,.69,.85),(.87,-.14,.53,.62)]):
  C=colors[j0];seed=1.77+j0;rs=[];segments=12;N=6
  for k in range(N):
   a=-1.30+(1.46+1.30)*k/(N-1);rrr=cos(a);row=[]
   for j in range(segments):
    t=2*pi*j/segments;rough=.92+.11*cos(3*t+seed)+.08*sin(5*t+seed*1.7+.7*k);Y=Hi*(.49+.53*sin(a));no=unit((cos(t)*rrr,sin(a)*1.14,sin(t)*rrr));row.append(trees.v((X+S*rrr*rough*cos(t),Y,Z+S*.84*rrr*rough*sin(t)),no,mul(C,.82+.15*(1+sin(a))*.5+.103*cos(t+.6*seed))))
   rs.append(row)
  for k in range(N-1):
   for j in range(segments):j2=(j+1)%segments;trees.quad(rs[k][j],rs[k+1][j],rs[k+1][j2],rs[k][j2])
 b.mesh('marina-residential-gardens',trees)
 d['objects']=[o for o in d['objects']if not(o['id'].startswith('b17-planted-shoulder-') and int(o['id'].split('-')[-1])%2==0)]
 n=0
 for i in range(350):
  left=i%2==0;u=R.uniform(.002,.439)if left else R.uniform(.601,1.03);v=(.626-.064*max(0,(u-.03)/.37))if left else (.672-.031*max(0,(u-.67)/.38));v+=R.uniform(-.04,.012)
  if not left and .626<u<.748 and abs(v-.657)<.006:continue
  p=ground(u,v)
  if not p:continue
  x,y,z=p;S=R.uniform(.66,1.48)*(1.09 if left else 1);b.put('marina-residential-gardens',(x,y-.10,z),(S,R.uniform(.89,1.69)*S,S*.86),R.uniform(-1.9,1.9),id='quarter-group-%d'%n);n+=1
  if n>=45:break
 # Only the rear untextured old tower is now retired, freeing more mesh residency for source art.
 used={o.get('instance')for o in d['objects']};d['templates']=[t for t in d['templates']if t['id']in used];tm={t['id']:t.get('mesh')for t in d['templates']};active={tm.get(o.get('instance'),o.get('mesh'))for o in d['objects']};d['meshes']=[m for m in d['meshes']if 'custom:'+m['id']in active]
def apply(src,out):
 d=json.load(open(src));b=Builder(d);b.n=38500;do(b);Path(out).write_text(json.dumps(d,separators=(',',':')))
if __name__=='__main__':apply(*sys.argv[1:3])
