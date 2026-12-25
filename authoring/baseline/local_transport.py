"""Opt-in real static finite-emitter visibility; shared in all studio/player/reflection views.
One std140 brick holds 960 cells × 12 emitter visibility bytes; upload only on changing content.
"""
from pathlib import Path
import sys
r=Path(sys.argv[1])/'source'
def sub(f,a,b,n=1):
 p=r/f;s=p.read_text();assert s.count(a)==n,(f,a,s.count(a));p.write_text(s.replace(a,b))
v='rattle-port/scene/src/document.rt';w='rattle-port/renderer/src/world_gpu.rt';l='rattle-port/renderer/src/lib.rt';g='rattle-port/renderer/src/gl.rt';day='rattle-port/renderer/src/daylight.rt';al='rattle-port/renderer/src/authored_lighting.rt'
sub('rattle-port/scene/src/assets.rt','fn hx(v:&Value','pub(crate) fn hx(v:&Value')
sub(v,'pub struct AuthoredLighting{pub locals:', '''// A conservative authored-utility stamp, not a security mechanism. Invalid on any static geometry,
 // template or finite-emitter edit; stale optional data is simply not used, including reopening in Studio.
fn visibility_stamp(top:&V,lights:&V)->R<String>{
 fn add(h:&mut u64,s:&str){for &b in s.as_bytes().iter().chain(std::iter::once(&255)){*h=(*h^u64::from(b)).wrapping_mul(1099511628211);}}
 fn value(h:&mut u64,v:Option<&V>){match v{
 None|Some(V::Null)=>add(h,"null"),Some(V::Bool(x))=>add(h,if *x{"true"}else{"false"}),Some(V::Number(x))=>{add(h,"n");add(h,x)},Some(V::Text(x))=>{add(h,"s");add(h,x)},
 Some(V::List(xs))=>{add(h,"[");for q in xs{value(h,Some(q));}add(h,"]")},Some(V::Object(xs))=>{add(h,"{");for(k,q)in xs{add(h,k);value(h,Some(q));}add(h,"}")}}}
 let mut h=14695981039346656037u64;
 for k in ["objects","templates","meshes"]{value(&mut h,opt(top,k)?);}
 value(&mut h,opt(lights,"local_lights")?);value(&mut h,match opt(lights,"daylight")?{Some(c)=>opt(c,"strips")?,None=>None});if let Some(V::List(xs))=opt(top,"skin")?{if !xs.is_empty(){value(&mut h,opt(top,"skin")?);}}Ok(format!("{h:016x}"))
}
pub struct AuthoredLighting{pub direct_field:Option<([f32;6],Vec<u8>)>,pub locals:''')
sub(v,'Ok(Self{locals,exposure,daylight})','Ok(Self{direct_field:None,locals,exposure,daylight})')
sub(v,'"local_lights","exposure","daylight"]','"local_lights","exposure","daylight","direct_visibility"]')
sub(v,'let lighting=AuthoredLighting::read(l)?;','''let mut lighting=AuthoredLighting::read(l)?;
 if let Some(f)=opt(l,"direct_visibility")?{keys(f,&["bounds","binding","transport"])?;let b=vecn::<6>(field(f,"bounds")?,-10000.,10000.)?;
 if(0..3).any(|j|b[j+3]-b[j]<0.1||b[j+3]-b[j]>512.){return Err(err("invalid authored lamp visibility bounds"))}
 let stamp=string(field(f,"binding")?)?;if stamp.len()!=16||!stamp.bytes().all(|x|x.is_ascii_hexdigit()){return Err(err("invalid lamp field binding"))}
 let bytes=crate::assets::hx(field(f,"transport")?,960*12)?;if bytes.len()!=960*12{return Err(err("lamp field requires a 16x6x10 RGB12 layout"))}
 if visibility_stamp(v,l)?==stamp{lighting.direct_field=Some((b,bytes));}
 }''')
for f in ['rattle-port/aero_lab/src/io_host.rt','explorer/aero_explore/src/render.rt']:sub(f,'g.set_authored_lighting(&local,light_art.exposure)?;','g.set_authored_lighting(&local,light_art.exposure)?;g.set_direct_field(light_art.direct_field.as_ref().map(|(b,v)|(*b,v.as_slice())))?;')
sub(l,'authored_lights:Vec<LocalLight>,','direct_field:Option<([f32;6],std::sync::Arc<[u8]>)>,authored_lights:Vec<LocalLight>,')
sub(l,'authored_lights:Vec::new(),','direct_field:None,authored_lights:Vec::new(),')
sub(l,'    pub fn set_authored_lighting','''    pub fn set_direct_field(&mut self,vis:Option<([f32;6],&[u8])>)->Result<(),String>{
 if let Some((b,bytes))=vis{if bytes.len()!=960*12||!b.iter().all(|x|x.is_finite())||(0..3).any(|i|b[i+3]-b[i]<0.1){return Err("bad static finite-light visibility".into());}
 if !self.direct_field.as_ref().is_some_and(|(prev,x)|prev==&b&&x.as_ref()==bytes){self.direct_field=Some((b,std::sync::Arc::from(bytes)));self.last_frame=None;}}
 else{self.direct_field=None;}Ok(())}
    pub fn set_authored_lighting''')
sub(l,'world.surface_maps(sky_yaw,','world.visibility_field(self.direct_field.as_ref())?;world.surface_maps(sky_yaw,',3)
sub(g,'    pub fn glGenBuffers(n:i32,out:*mut H);','''    pub fn glGetUniformBlockIndex(program:H,name:*const std::os::raw::c_char)->H;
    pub fn glUniformBlockBinding(program:H,block:H,binding:H);pub fn glBindBufferBase(target:H,index:H,buffer:H);
    pub fn glGenBuffers(n:i32,out:*mut H);''')
sub(w,'/* WORLD_LOCAL_LIGHTS */\n','''// Static finite-light visibility, 16 x 6 x 10 nodes per bounded authored cell. 15 KiB std140.
layout(std140) uniform StaticLampVisibility{uvec4 lampNode[960];};uniform int directFieldOn;uniform vec3 directMin,directMax;
float transNode(ivec3 c,int k){uvec4 words=lampNode[(c.z*6+c.y)*16+c.x];uint bits=words[k/4];return float((bits>>uint((k%4)*8))&255u)/255.;}
float fixtureV(vec3 p,int k){
 if(directFieldOn==0)return 1.;vec3 g=(p-directMin)/(directMax-directMin);
 if(any(lessThan(g,vec3(0.)))||any(greaterThan(g,vec3(1.))))return 1.;
 vec3 coord=g*vec3(15.,5.,9.);ivec3 q=clamp(ivec3(floor(coord)),ivec3(0),ivec3(14,4,8));vec3 f=coord-vec3(q);float T=0.;
 for(int i=0;i<8;i++){ivec3 o=ivec3(i&1,(i>>1)&1,(i>>2)&1);vec3 w=mix(vec3(1.)-f,f,vec3(o));T+=w.x*w.y*w.z*transNode(q+o,k);}
 vec3 border=min(coord,vec3(15.,5.,9.)-coord);return mix(1.,T,smoothstep(0.,.7,min(border.x,min(border.y,border.z))));
}
/* WORLD_LOCAL_LIGHTS */
''')
sub(w,'let model=p.loc(if instanced','''unsafe{let b=glGetUniformBlockIndex(p.0,b"StaticLampVisibility\\0".as_ptr().cast());if b!=u32::MAX{glUniformBlockBinding(p.0,b,4);}}
        let model=p.loc(if instanced''')
sub(w,'pub struct WorldPass {maps:','pub struct WorldPass {vis_buffer:Buffer,vis_cache:Option<std::sync::Arc<[u8]>>,maps:')
sub(w,'Ok(Self{maps:Default::default(),one,many,checker,','''let vis_buffer=Buffer::new()?;unsafe{glBindBuffer(0x8A11,vis_buffer.0);glBufferData(0x8A11,960*16,std::ptr::null(),0x88E8);glBindBufferBase(0x8A11,4,vis_buffer.0);glBindBuffer(0x8A11,0);if glGetError()!=0{return Err("lamp visibility buffer allocation failed".into())}}
        Ok(Self{vis_buffer,vis_cache:None,maps:Default::default(),one,many,checker,''')
sub(w,'    pub fn surface_maps(&self,','''    pub fn visibility_field(&mut self,v:Option<&([f32;6],std::sync::Arc<[u8]>)>)->Result<(),String>{
 let mut b=[0.;6];if let Some((bounds,bytes))=v{b=*bounds;if !self.vis_cache.as_ref().is_some_and(|cached|std::sync::Arc::ptr_eq(cached,bytes)){let mut cpu=vec![0xffffffffu32;960*4];for(i,q)in bytes.chunks_exact(12).enumerate(){for k in 0..3{let j=k*4;cpu[i*4+k]=u32::from_le_bytes([q[j],q[j+1],q[j+2],q[j+3]]);}}unsafe{glBindBuffer(0x8A11,self.vis_buffer.0);glBufferData(0x8A11,960*16,cpu.as_ptr().cast(),0x88E8);glBindBuffer(0x8A11,0);}self.vis_cache=Some(bytes.clone());}}
 unsafe{glBindBufferBase(0x8A11,4,self.vis_buffer.0);}let set=|p:&WorldProgram|{p.bind();p.p.integer("directFieldOn",i32::from(v.is_some()));p.p.v3("directMin",[b[0],b[1],b[2]]);p.p.v3("directMax",[b[3],b[4],b[5]]);};if let Some((p,_))=&self.many{set(p)}set(&self.one);if unsafe{glGetError()}!=0{return Err("finite-light visibility upload failed".into());}Ok(())}
    pub fn surface_maps(&self,''')
sub(al,'outLight+=lightWaterPath(p,localPosition[i])*','outLight+=fixtureV(p,i)*lightWaterPath(p,localPosition[i])*')
# World and displayed pond are separate programs. Visibility brick applies to genuine dry/wet receivers in the world now.
sub(w,'crate::daylight::SURFACE_GLSL));','crate::daylight::SURFACE_GLSL.replace("sum+=power*stripColor[i]","sum+=fixtureV(p,4+i)*power*stripColor[i]")));')
