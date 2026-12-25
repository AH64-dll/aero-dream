"""Spatially bounded daylight volumes for true light shafts, not a color wash over dark shops."""
from pathlib import Path
import sys
p=Path(sys.argv[1])
def sub(f,a,b,n=1):
 f=p/f;s=f.read_text();assert s.count(a)==n,(f,a[:75],s.count(a));f.write_text(s.replace(a,b))
sub('scene/src/document.rt','pub struct AuthoredAir{pub air_scatter','pub struct AuthoredAir{pub scatter_cell:Option<[f32;8]>,pub air_scatter')
sub('scene/src/document.rt','keys(v,&["air_scatter"','keys(v,&["scatter_cell","air_scatter"')
sub('scene/src/document.rt',' Ok(Self{air_scatter,sky_response,',''' let scatter_cell=if let Some(k)=opt(v,"scatter_cell")?{let x=vecn::<8>(k,-10000.,10000.)?;if x[6]<=0.||x[6]>0.25||x[7]<=0.||x[7]>12.||(0..3).any(|j|x[j+3]-x[j]<0.1)||air_scatter==[0.;3]{return Err(err("invalid bounded light shaft"));}Some(x)}else{None};
 Ok(Self{scatter_cell,air_scatter,sky_response,''')
sub('aero_lab/src/io_host.rt','g.set_air_scatter(air.map_or([0.;3],|a|a.air_scatter))?;','g.set_air_scatter(air.map_or([0.;3],|a|a.air_scatter),air.and_then(|a|a.scatter_cell))?;')
sub('renderer/src/lib.rt','    air_scatter:[f32;3],sky_response:','    scatter_cell:Option<[f32;8]>,air_scatter:[f32;3],sky_response:')
sub('renderer/src/lib.rt','Ok(Self{air_scatter:[0.;3],','Ok(Self{scatter_cell:None,air_scatter:[0.;3],')
sub('renderer/src/lib.rt','set_air_scatter(&mut self,v:[f32;3])','set_air_scatter(&mut self,v:[f32;3],cell:Option<[f32;8]>)')
sub('renderer/src/lib.rt','       self.air_scatter=v;self.last_frame=None;Ok(())}','''       if let Some(x)=cell{if !x.iter().all(|e|e.is_finite()) || x[6]<=0. || x[6]>0.25 || x[7]<=0. || x[7]>12. || (0..3).any(|j|x[j+3]-x[j]<0.1){return Err("invalid light shaft hull".into());}}
       self.scatter_cell=cell;self.air_scatter=v;self.last_frame=None;Ok(())}''')
sub('renderer/src/lib.rt','self.sky_response,self.air_scatter)','self.sky_response,self.air_scatter,self.scatter_cell)',3)
sub('renderer/src/world_gpu.rt','response:[f32;3],scatter:[f32;3])','response:[f32;3],scatter:[f32;3],cell:Option<[f32;8]>)')
sub('renderer/src/world_gpu.rt','p.p.v3("airScatter",scatter);','p.p.v3("airScatter",scatter);let v=cell.unwrap_or([0.;8]);p.p.v3("scatterMin",[v[0],v[1],v[2]]);p.p.v3("scatterMax",[v[3],v[4],v[5]]);p.p.v3("scatterDensity",[v[6],v[7],0.]);')
sub('renderer/src/world_gpu.rt','uniform vec3 airScatter;','uniform vec3 airScatter,scatterMin,scatterMax,scatterDensity;')
sub('renderer/src/world_gpu.rt',' float seg=path/10., stepT=exp(-dayAir.x*seg),T=1.;vec3 added=vec3(0.);',''' float seg=path/10.,T=1.;vec3 added=vec3(0.);
 float from=dayAir.y,to=D;bool bounded=scatterDensity.x>0.;
 if(bounded){
  // Ordinary background haze is distinct from an authored sunbeam. Dark retail recesses remain
  // dark when their view rays do not enter the air beneath the high clerestory aperture.
  encoded=mix(dayHaze,encoded,exp(-dayAir.x*path));
  vec3 safeRay=mix(ray,vec3(1.e-7),lessThan(abs(ray),vec3(1.e-7)));
  vec3 ta=(scatterMin-eye)/safeRay,tb=(scatterMax-eye)/safeRay;vec3 lo=min(ta,tb),hi=max(ta,tb);
  from=max(.04,max(lo.x,max(lo.y,lo.z)));to=min(D,min(hi.x,min(hi.y,hi.z)));
  if(to<=from)return encoded;
  seg=(to-from)/10.;
 }''')
sub('renderer/src/world_gpu.rt','  float dst=dayAir.y+(float(j)+.5)*seg;vec3 w=eye+ray*dst;','''  float dst=from+(float(j)+.5)*seg;vec3 w=eye+ray*dst;
  float sigma=dayAir.x;
  if(bounded){vec3 edge=min(w-scatterMin,scatterMax-w);
    sigma=scatterDensity.x*smoothstep(0.,scatterDensity.y,min(edge.x,min(edge.y,edge.z)));}
  float stepT=exp(-sigma*seg);''')
