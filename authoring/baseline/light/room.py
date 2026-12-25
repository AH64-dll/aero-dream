"""Supporting optical daylight: optional geometry-captured irradiance in a bounded indoor probe."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 d=r/'scene/src/document.rt'
 replace(d,'pub mirror_glazing:bool,pub ceramic_probe_radius:f32','pub mirror_glazing:bool,pub probe_bounce:f32,pub ceramic_probe_radius:f32')
 replace(d,'keys(v,&["ceramic_probe_radius"','keys(v,&["probe_bounce","ceramic_probe_radius"')
 replace(d,' Ok(Self{ceramic_probe_radius,',''' let probe_bounce=opt(v,"probe_bounce")?.map(|v|number(v,0.,1.)).transpose()?.unwrap_or(0.);
 if probe_bounce>0. && (ceramic_probe_radius<=0. || !cinematic_optics){return Err(err("probe_bounce requires a bounded cinematic room probe"));}
 Ok(Self{probe_bounce,ceramic_probe_radius,''')
 l=r/'renderer/src/lib.rt'
 replace(l,'    ceramic_probe_radius:f32,reflect_probe:','    probe_bounce:f32,ceramic_probe_radius:f32,reflect_probe:')
 replace(l,'            ceramic_probe_radius:0.,reflect_probe:','            probe_bounce:0.,ceramic_probe_radius:0.,reflect_probe:')
 replace(l,'    pub fn set_ceramic_probe_radius','    pub fn set_probe_bounce(&mut self,g:f32){self.probe_bounce=g.clamp(0.,1.);self.last_frame=None;}\n    pub fn set_ceramic_probe_radius')
 replace(l,'self.reflect_probe.filter(|_|v.shapes.iter().any','self.reflect_probe.filter(|_|self.probe_bounce>0. || v.shapes.iter().any')
 replace(l,'world.ceramic_room([p[0],p[1],p[2]],self.ceramic_probe_radius);','world.ceramic_room([p[0],p[1],p[2]],self.ceramic_probe_radius,self.probe_bounce);')
 replace(l,'world.ceramic_room([0.;3],0.);','world.ceramic_room([0.;3],0.,0.);')
 for f in [r/'aero_lab/src/io_host.rt',p/'source/explorer/aero_explore/src/render.rt']:
  if f.is_file():replace(f,'g.set_ceramic_probe_radius(air.','g.set_probe_bounce(air.map_or(0.,|a|a.probe_bounce));g.set_ceramic_probe_radius(air.')
 w=r/'renderer/src/world_gpu.rt'
 replace(w,'self.ceramic_room([0.;3],0.);','self.ceramic_room([0.;3],0.,0.);')
 replace(w,'ceramic_room(&self,center:V3,r:f32){','ceramic_room(&self,center:V3,r:f32,gain:f32){')
 replace(w,'p.p.scalar("ceramicRoomRadius",r);','p.p.scalar("roomBounce",gain);p.p.scalar("ceramicRoomRadius",r);')
 replace(w,'uniform vec3 ceramicRoomCenter;','uniform float roomBounce;uniform vec3 ceramicRoomCenter;')
 replace(w,'result=irradiance*mix(rgb,vec3(0),metallic)+sunVisible','''if(roomBounce>0. && roomProbeOn!=0 && ceramicRoomRadius>.01 && metallic<1.){
 // Approximate one diffuse bounce from the ACTUAL room capture already used for the
 // clearcoat lobe. Four ring samples + a centre sample in a cosine-weighted hemisphere;
 // angular cells are prefiltered, not sharp reflected pictures painted on geometry.
 // Alpha coverage distinguishes geometry hits from the sky and is integrated separately.
 vec3 offset=pos-ceramicRoomCenter;float rad=ceramicRoomRadius,rel=length(offset)/rad;
 if(rel<1.){
  vec3 T=normalize(cross(abs(N.y)<.95?vec3(0,1,0):vec3(0,0,1),N));vec3 B=cross(N,T);
  vec3 gained=vec3(0.);float occupancy=0.;
  for(int i=0;i<5;i++){vec3 D=N;float wt=.28;
    if(i>0){vec3 axis=i==1?T:i==2?-T:i==3?B:-B;D=.607*N+.795*axis;wt=.18;}
    float b=dot(offset,D);float reach=-b+sqrt(max(.0001,b*b+rad*rad-dot(offset,offset)));
    vec4 cell=textureLod(reflectedRoom,normalize(offset+D*reach),4.65);
    if(cell.a<.0001)continue;vec3 z=clamp(cell.rgb/cell.a,0.,1.);
    vec3 y=mix(z/12.92,pow((z+.055)/1.055,vec3(2.4)),step(vec3(.04045),z));
    vec3 qa=2.51-2.43*y,qb=.03-.59*y;
    vec3 radiance=clamp((-qb+sqrt(qb*qb+.56*qa*y))/(2.*qa*max(.01,localExposure)),0.,2.5);
    gained+=wt*cell.a*radiance;occupancy+=wt*cell.a;
  }
  // Replace occupied fraction of chosen numeric ambience; no additional unbounded
  // photon multiplier. Smooth falloff into ordinary lighting at the region boundary.
  irradiance+=roomBounce*(1.-smoothstep(.6,1.,rel))*sqrt(max(0.,skyAccess))*(gained-occupancy*irradiance);
 }
}
result=irradiance*mix(rgb,vec3(0),metallic)+sunVisible''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
