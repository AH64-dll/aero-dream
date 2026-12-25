"""Opt-in finite view-ray daylight scattering through actual scene geometry, not a baked depth/color overlay."""
from pathlib import Path
import sys
p=Path(sys.argv[1])
def edit(file,a,b,n=1):
 f=p/file;s=f.read_text()
 if s.count(a)!=n:raise ValueError((file,a[:76],s.count(a),n))
 f.write_text(s.replace(a,b))
edit('scene/src/document.rt','pub struct AuthoredAir{pub sky_response','pub struct AuthoredAir{pub air_scatter:[f32;3],pub sky_response')
edit('scene/src/document.rt','keys(v,&["sky_response"','keys(v,&["air_scatter","sky_response"')
edit('scene/src/document.rt',' Ok(Self{sky_response,lens_response,probe_bounce,',''' let air_scatter=if let Some(k)=opt(v,"air_scatter")?{let x=vecn::<3>(k,0.,2.)?;if x[1]>0.85 || x[2]>1.{return Err(err("air_scatter: 0..2 directed scatter, 0..0.85 phase, 0..1 diffuse skylight"));}x}else{[0.;3]};
 Ok(Self{air_scatter,sky_response,lens_response,probe_bounce,''')
edit('aero_lab/src/io_host.rt','g.set_photography(air.','g.set_air_scatter(air.map_or([0.;3],|a|a.air_scatter))?;g.set_photography(air.')
edit('renderer/src/lib.rt','    sky_response:[f32;3],lens_response:[f32;3],','    air_scatter:[f32;3],sky_response:[f32;3],lens_response:[f32;3],')
edit('renderer/src/lib.rt','Ok(Self{sky_response:[0.;3],','Ok(Self{air_scatter:[0.;3],sky_response:[0.;3],')
edit('renderer/src/lib.rt','    pub fn set_photography','''    pub fn set_air_scatter(&mut self,v:[f32;3])->Result<(),String>{
       if !(0.0..=2.).contains(&v[0]) || !(0.0..=0.85).contains(&v[1]) || !(0.0..=1.).contains(&v[2]){return Err("invalid aerial scattering".into());}
       self.air_scatter=v;self.last_frame=None;Ok(())}
    pub fn set_photography''')
edit('renderer/src/lib.rt','.surface_maps(sky_yaw,self.sky_response)','.surface_maps(sky_yaw,self.sky_response,self.air_scatter)',3)
edit('renderer/src/world_gpu.rt','fn surface_maps(&self,yaw:Option<f32>,response:[f32;3])','fn surface_maps(&self,yaw:Option<f32>,response:[f32;3],scatter:[f32;3])')
edit('renderer/src/world_gpu.rt','p.p.v3("skyResponse",response);','p.p.v3("skyResponse",response);p.p.v3("airScatter",scatter);')
edit('renderer/src/world_gpu.rt','/* DAYLIGHT */\nfloat aHash','''/* DAYLIGHT */
uniform vec3 airScatter;
// Single scattering of actual sunlight along the eye ray. At each finite portion of the path
// sample the directional depth map and (separately) the transmitted coated-glass ray. Blockers
// and camera move in world space; no depth matte, painted light shaft or frame-specific lookup.
vec3 litAerial(vec3 encoded,vec3 P){
 vec3 ray=P-eye;float D=length(ray),path=max(0.,D-dayAir.y);
 if(path<.005)return encoded;
 ray/=max(D,.001);
 float g=airScatter.y,mu=dot(ray,-sundir);
 float phase=clamp((1.-g*g)/pow(max(.055,1.+g*g-2.*g*mu),1.5),.17,2.8);
 float seg=path/10., stepT=exp(-dayAir.x*seg),T=1.;vec3 added=vec3(0.);
 vec3 sky=pow(max(dayHaze,vec3(0.)),vec3(2.2));vec3 sunHue=sun/max(.001,max(sun.r,max(sun.g,sun.b)));
 for(int j=0;j<10;j++){
  float dst=dayAir.y+(float(j)+.5)*seg;vec3 w=eye+ray*dst;
  vec3 q=(dayMatrix*vec4(w,1.)).xyz*.5+.5;float open=1.;
  if(all(greaterThan(q,vec3(.001)))&&all(lessThan(q,vec3(.999)))){
   vec2 pix=vec2(1./float(textureSize(sunDepth,0).x));
   open=.4*texture(sunDepth,vec3(q.xy,q.z-.00009))
        +.15*texture(sunDepth,vec3(q.xy+pix*vec2(2.,0.),q.z-.00009))
        +.15*texture(sunDepth,vec3(q.xy-pix*vec2(2.,0.),q.z-.00009))
        +.15*texture(sunDepth,vec3(q.xy+pix*vec2(0.,2.),q.z-.00009))
        +.15*texture(sunDepth,vec3(q.xy-pix*vec2(0.,2.),q.z-.00009));
   if(glazingThrough<.999){float clear=texture(glazingDepth,vec3(q.xy,q.z-.00009));open*=mix(glazingThrough,1.,clear);}
  }
  vec3 scattering=sky*airScatter.z+mix(sky,sunHue,.50)*open*phase*airScatter.x;
  added+=T*(1.-stepT)*scattering;T*=stepT;
 }
 return pow(max(vec3(0.),T*pow(max(encoded,0.),vec3(2.2))+added),vec3(1./2.2));
}
float aHash''')
edit('renderer/src/world_gpu.rt','if(dayOn!=0 && dayAir.x>0.)encoded=mix(dayHaze,encoded,exp(-dayAir.x*max(0.,length(eye-pos)-dayAir.y)));','if(dayOn!=0 && dayAir.x>0.){if(any(notEqual(airScatter,vec3(0.))))encoded=litAerial(encoded,pos);else encoded=mix(dayHaze,encoded,exp(-dayAir.x*max(0.,length(eye-pos)-dayAir.y)));}')
