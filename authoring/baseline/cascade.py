"""Opt-in nested directional occlusion volumes. All caster and receiver coordinates are world space."""
from pathlib import Path
import sys
root=Path(sys.argv[1])
def sub(name,old,new):
 f=root/'source'/name;s=f.read_text();assert s.count(old)==1,(name,old,s.count(old));f.write_text(s.replace(old,new))
d='rattle-port/renderer/src/daylight.rt';v='rattle-port/scene/src/document.rt'
for p in[d,v]:sub(p,'pub struct Daylight{pub glazing_through','pub struct Daylight{pub far_shadow:Option<[f32;4]>,pub glazing_through')
for p in['rattle-port/aero_lab/src/io_host.rt','explorer/aero_explore/src/render.rt']:sub(p,'renderer::Daylight{glazing_through:c.glazing_through','renderer::Daylight{far_shadow:c.far_shadow,glazing_through:c.glazing_through')
sub(v,'"strips","film","lens","glazing_through"','"strips","film","lens","glazing_through","far_shadow"')
sub(v,'   Some(Daylight{glazing_through:','''   let far_shadow=if let Some(s)=opt(c,"far_shadow")?{let x=vecn::<4>(s,-10000.,10000.)?;if !(2.0..=600.).contains(&x[3]){return Err(err("far_shadow requires [cx,cy,cz,span 2..600m]"))}Some(x)}else{None};
   Some(Daylight{far_shadow,glazing_through:''')
sub(d,' if !(0.0..=1.).contains(&self.glazing_through)',''' if let Some(s)=self.far_shadow{if !s[..3].iter().all(|v|(-10000.0..=10000.).contains(v))||!(2.0..=600.).contains(&s[3]){return Err("invalid far shadow volume".into())}}
 if !(0.0..=1.).contains(&self.glazing_through)''')
sub(d,'pub(super) struct ShadowMap{glazing:','pub(super) struct ShadowMap{far:Option<Box<ShadowMap>>,far_active:bool,glazing:')
sub(d,'Ok(Self{glazing:None','Ok(Self{far:None,far_active:false,glazing:None')
sub(d,' self.glazing_active=false;',''' self.far_active=false;
 if let Some(x)=c.far_shadow{let cfg=Daylight{far_shadow:None,center:[x[0],x[1],x[2]],span:x[3],glazing_through:1.,..*c};
  if self.far.is_none(){self.far=Some(Box::new(Self::new()?));}
  self.far.as_mut().ok_or("far shadow target missing")?.render_layer(&cfg,sun,tick,shapes.clone(),models,false)?;self.far_active=true;
 }
 self.glazing_active=false;''')
sub(d,'self.world=matrix(c,sun);let _restore=RestoreFbo::new();unsafe{glActiveTexture(TEX0+14);','self.world=matrix(c,sun);let _restore=RestoreFbo::new();unsafe{glActiveTexture(TEX0+12);glBindTexture(TEX,0);glActiveTexture(TEX0+14);')
sub(d,'fn bind(&self){unsafe{glActiveTexture(TEX0+UNIT);','fn bind(&self){unsafe{glActiveTexture(TEX0+12);glBindTexture(TEX,if self.far_active{self.far.as_ref().map_or(0,|s|s.depth.0)}else{0});glActiveTexture(TEX0+UNIT);')
sub(d,'p.integer("glazingDepth",14);','p.integer("farSunDepth",12);p.integer("farOn",0);p.integer("glazingDepth",14);')
sub(d,'p.matrix("dayMatrix",&s.world);','''if let (Some(x),Some(f))=(c.far_shadow,s.far.as_ref()){if s.far_active{p.integer("farOn",1);p.matrix("farDayMatrix",&f.world);p.v3("farParams",[c.strength,(c.softness*SIZE as f32/x[3]).clamp(0.6,8.),x[3]]);}}p.matrix("dayMatrix",&s.world);''')
sub(d,'uniform int dayOn;uniform sampler2DShadow','''uniform int farOn;uniform mat4 farDayMatrix;uniform vec3 farParams;uniform sampler2DShadow farSunDepth;
float remoteSun(vec3 p,float nl){
 if(farOn==0)return 1.;
 vec3 c=(farDayMatrix*vec4(p,1.)).xyz*.5+.5;
 if(any(lessThanEqual(c,vec3(0.)))||any(greaterThanEqual(c,vec3(1.))))return 1.;
 float texel=1./float(textureSize(farSunDepth,0).x);
 // Derivative correction places filter taps on a sloping or nearly parallel receiving plane.
 vec3 dx=dFdx(c),dy=dFdy(c);float det=dx.x*dy.y-dx.y*dy.x;
 vec2 dz=abs(det)>1.e-14?clamp(vec2(dx.z*dy.y-dx.y*dy.z,dx.x*dy.z-dx.z*dy.x)/det,vec2(-3.),vec2(3.)):vec2(0.);
 float b=farParams.z*texel*(.22+1.2*(1.-nl))/(4.*farParams.z+128.);
 float z=c.z-b-dot(abs(dz),vec2(texel)),r=texel*farParams.y,vis=0.;
 for(int i=0;i<8;i++){float a=float(i)*2.399963;vec2 t=vec2(cos(a),sin(a))*r*sqrt((float(i)+.5)*.125);vis+=texture(farSunDepth,vec3(c.xy+t,z+dot(dz,t)));}
 float edge=smoothstep(0.,(farParams.y+2.)*texel,min(min(c.x,c.y),min(1.-c.x,1.-c.y)));return mix(1.,vis*.125,farParams.x*edge);
}
uniform int dayOn;uniform sampler2DShadow''')
sub(d,'greaterThanEqual(coord,vec3(1.))))return 1.;','greaterThanEqual(coord,vec3(1.))))return remoteSun(p,clamp(dot(N,-incoming),0.,1.));')
sub(d,'float solid=mix(1.,s/12.,dayParams.x*e);','''float solid=mix(1.,s/12.,dayParams.x*e);
 if(farOn!=0 && e<1.)solid=mix(remoteSun(p,nl),mix(1.,s/12.,dayParams.x),e);''')
