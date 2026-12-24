"""Install scene-authored spectral sky and lens response. Does not read footage."""
from pathlib import Path
import sys
p=Path(sys.argv[1])
def sub(file, changes):
 f=p/file;s=f.read_text()
 for a,b in changes:
  if a not in s: raise ValueError((f,a))
  s=s.replace(a,b)
 f.write_text(s)
# Air is Copy and travels through the same Studio and grounded-player configure path.
sub('scene/src/document.rt',[
 ('pub struct AuthoredAir{pub mirror_glazing','pub struct AuthoredAir{pub sky_response:[f32;3],pub lens_response:[f32;3],pub mirror_glazing'),
 ('keys(v,&["ceramic_probe_radius"','keys(v,&["sky_response","lens_response","ceramic_probe_radius"'),
 ('Ok(Self{ceramic_probe_radius,submerged_heave','''let sky_response=if let Some(k)=opt(v,"sky_response")?{let x=vecn::<3>(k,-2.,2.)?;if !(0.0..=1.).contains(&x[0])||!(0.0..=1.).contains(&x[1]){return Err(err("sky_response requires 0..1 polarization, 0..1 haze and -2..2 sky EV"));}x}else{[0.;3]};
 let lens_response=if let Some(k)=opt(v,"lens_response")?{let x=vecn::<3>(k,-2.,2.)?;if !(0.0..=1.).contains(&x[0])||!(0.0..=1.).contains(&x[1]){return Err(err("lens_response requires 0..1 diffusion, 0..1 contrast and -2..2 EV"));}x}else{[0.;3]};
 Ok(Self{sky_response,lens_response,ceramic_probe_radius,submerged_heave''')])
sub('aero_lab/src/io_host.rt',[('g.set_atmosphere(atmosphere)?;','g.set_atmosphere(atmosphere)?;g.set_photography(air.map_or([0.;3],|a|a.sky_response),air.map_or([0.;3],|a|a.lens_response))?;')])
sub('renderer/src/lib.rt',[
 ('pub struct OfflineRenderer{','pub struct OfflineRenderer{\n    sky_response:[f32;3],lens_response:[f32;3],'),
 ('Ok(Self{data:Some(Device{','Ok(Self{sky_response:[0.;3],lens_response:[0.;3],data:Some(Device{'),
 ('    pub fn set_daylight','''    /// Artist-specified optics only. Legacy scenes choose exact identity, including history resets.
    pub fn set_photography(&mut self,sky:[f32;3],lens:[f32;3])->Result<(),String>{
        for c in [sky,lens]{if !(0.0..=1.).contains(&c[0]) || !(0.0..=1.).contains(&c[1]) || !(-2.0..=2.).contains(&c[2]){return Err("invalid photographic response".into());}}
        self.sky_response=sky;self.lens_response=lens;self.last_frame=None;Ok(())
    }
    pub fn set_daylight'''),
 ('.set_sky_map(sky_yaw)', '.set_sky_map(sky_yaw,self.sky_response)'),
 ('.surface_maps(sky_yaw)', '.surface_maps(sky_yaw,self.sky_response)'),
 ('c.lens[2]>0.));','c.lens[2]>0. || self.lens_response!=[0.;3]));'),
 ('c.film,c.lens)?','c.film,c.lens,self.lens_response)?')])
sky='''uniform vec3 skyResponse;
// Aerosol horizon pedestal and polarizing exposure in approximately linear radiance.
// Apply only to the sky hemisphere (and to a reflected sky ray), never screen-space
// blue masking. Neutral clouds and near-white forward scatter attenuate polarisation.
vec3 skyRadiance(vec3 srgb,float altitude){
 if(all(equal(skyResponse,vec3(0.))))return srgb;
 float h=clamp(altitude,0.,1.);
 vec3 c=pow(max(srgb,vec3(0.)),vec3(2.2));
 float blue=clamp((srgb.b-srgb.r)/max(srgb.b,.03),0.,1.);
 float polar=skyResponse.x*smoothstep(.14,.82,blue)*(1.-exp(-10.*h));
 c*=exp(-polar*vec3(1.40,.69,.31));
 float optical=skyResponse.y*3.6*exp(-pow(h/.16,2.60));
 vec3 scattered=vec3(.56,.76,.92);
 c=mix(c,scattered,1.-exp(-optical));
 c*=exp2(skyResponse.z);
 return pow(clamp(c,0.,1.),vec3(1./2.2));
}
'''
sub('renderer/src/sky.rt',[('pub fn set_sky_map(&self,yaw:Option<f32>)','pub fn set_sky_map(&self,yaw:Option<f32>,response:[f32;3])'),('glUseProgram(self.p.0);glUniform1i(self.p.loc("surfaceOn")','glUseProgram(self.p.0);self.p.v3("skyResponse",response);glUniform1i(self.p.loc("surfaceOn")')])
sub('renderer/src/world_gpu.rt',[('uniform sampler2D envSky, turf;',sky+'uniform sampler2D envSky, turf;'),('return textureLod(envSky,vec2(fract(clUV.x),clamp(clUV.y,0.,1.)),lod).rgb;','return skyRadiance(textureLod(envSky,vec2(fract(clUV.x),clamp(clUV.y,0.,1.)),lod).rgb,d.y);'),('fn surface_maps(&self,yaw:Option<f32>)','fn surface_maps(&self,yaw:Option<f32>,response:[f32;3])'),('p.bind();p.p.integer("surfaceOn"','p.bind();p.p.v3("skyResponse",response);p.p.integer("surfaceOn"')])
sub('distribution/resources/shaders/archive-sky.frag',[('uniform sampler2D envSky;',sky+'uniform sampler2D envSky;'),('return col;\n    }','return skyRadiance(col,d.y);\n    }')])
sub('renderer/src/film_grade.rt',[
 ('strength:[f32;3],lens:[f32;3])','strength:[f32;3],lens:[f32;3],response:[f32;3])'),
 ('self.p.v3("strength",strength);','self.p.v3("strength",strength);self.p.v3("response",response);'),
 ('uniform sampler2D sourceImage,sourceDepth;','uniform vec3 response;\nuniform sampler2D sourceImage,sourceDepth;'),
 (' dst=vec4(clamp(c,0.,1.),1.);',''' if(any(notEqual(response,vec3(0.)))){
   // Mixed-lobe PSF in scene radiance, calibrated to an image height of 1080:
   // near lobe transfers fine detail, broad lobe is gated to luminous values.
   // Optical scattering may cross depth boundaries; actual defocus above is depth aware.
   float l=log2(max(.25,projection.z/1080.));
   vec3 close=pow(max(textureLod(sourceImage,uv,clamp(1.55+l,0.,8.)).rgb,0.),vec3(2.2));
   vec3 linear=pow(max(c,0.),vec3(2.2));
   linear=mix(linear,close,min(.66,response.x*.64));
   vec3 wide=pow(max(textureLod(sourceImage,uv,clamp(3.9+l,0.,8.)).rgb,0.),vec3(2.2));
   float luminous=smoothstep(.22,.95,dot(wide,vec3(.2126,.7152,.0722)));
   linear=mix(linear,wide,response.x*.25*luminous)*exp2(response.z);
   vec3 film=pow(max(linear,0.),vec3(1./2.2));
   float y=dot(film,vec3(.2126,.7152,.0722));float ym=clamp(y,0.,1.);
   // Continuous toe and shoulder; scale chroma together to preserve hue.
   float yc=mix(ym,ym*ym*(3.-2.*ym),response.y*.58);
   c=film*(yc/max(.0001,ym));
 }
 dst=vec4(clamp(c,0.,1.),1.);''')])
sub('distribution/resources/shaders/pond-optics.frag',[('uniform sampler2D envSky;',sky+'uniform sampler2D envSky;'),('return col;\n    }','return skyRadiance(col,d.y);\n    }')])
