"""Optional underwater incident radiance for a physically distinct aquarium chart; not postprocess."""
from pathlib import Path
from shoal import replace
def apply(p):
 p=Path(p);r=p/'source/rattle-port' if (p/'source/rattle-port').exists() else p
 w=r/'renderer/src/world_gpu.rt';l=r/'renderer/src/lib.rt'
 # The preset already requires a bounded water film. No existing scenes change.
 a=l.read_text();src='world.tank_volume(self.tank);';dest='world.tank_volume(self.tank,self.water_spectrum==8);'
 if src in a:
  if a.count(src)!=3:raise ValueError('all three room/water/world passes must be patched')
  l.write_text(a.replace(src,dest))
 replace(w,'tank_volume(&self,volume:Option<[f32;6]>){','tank_volume(&self,volume:Option<[f32;6]>,incident:bool){')
 replace(w,'p.bind();p.p.integer("tankOn",volume.is_some() as i32);','p.bind();p.p.integer("incidentWater",i32::from(incident&&volume.is_some()));p.p.integer("tankOn",volume.is_some() as i32);')
 replace(w,'uniform sampler2D waveLight;uniform int tankOn;uniform vec3 tankMin,tankMax;','uniform sampler2D waveLight; // tank bounds declared ahead of actual source lighting')
 replace(w,'/* WORLD_LOCAL_LIGHTS */\n/* DAYLIGHT */','''uniform int tankOn,incidentWater;uniform vec3 tankMin,tankMax;
vec3 lightWaterPath(vec3 p,vec3 end){
 if(incidentWater==0)return vec3(1.);
 // Closed slab intersection in world metres. Handles an emitter on either side,
 // one in the water, or illumination reaching an entirely dry room surface.
 vec3 m=end-p;float dist=length(m);if(dist<.0001)return vec3(1.);
 vec3 v=m/dist,safe=mix(sign(v)*max(abs(v),vec3(.00001)),vec3(.00001),lessThan(abs(v),vec3(.00001)));
 vec3 a=(tankMin-p)/safe,b=(tankMax-p)/safe,lo=min(a,b),hi=max(a,b);
 float entry=max(0.,max(lo.x,max(lo.y,lo.z))),exitD=min(dist,min(hi.x,min(hi.y,hi.z)));
 float lengthM=max(0.,exitD-entry);
 return exp(-lengthM*vec3(.73,.34,.265));
}
/* WORLD_LOCAL_LIGHTS */
/* DAYLIGHT */''')
 replace(r/'renderer/src/authored_lighting.rt','outLight+=localColor[i]*energy*incidence*','outLight+=lightWaterPath(p,localPosition[i])*localColor[i]*energy*incidence*')
 replace(r/'renderer/src/daylight.rt','sum+=power*stripColor[i]*(highlight*F+diff*.32*rgb*(1.-metal));','sum+=power*stripColor[i]*(lightWaterPath(p,p+s)*highlight*F+lightWaterPath(p,p+d)*diff*.32*rgb*(1.-metal));')
 replace(w,'result=irradiance*mix(rgb,vec3(0),metallic)+sunVisible(pos,N,sundir)*light(sun,sundir,rgb,V,N);','''if(incidentWater!=0 && inMedium(pos)){
 // A bounded exhibit is lit mainly from above. Gross hemispheric diffuse lighting
 // on the belly is lower than on upper normals, but there is still blue-green
 // return from the actual water column. The floor never becomes a white light.
 vec3 overhead=lightWaterPath(pos,pos+vec3(0.,75.,0.));
 float skyFacing=smoothstep(-.8,.75,N.y);
 irradiance=irradiance*overhead*mix(.18,1.,skyFacing)+
   (1.-skyFacing)*vec3(.008,.041,.056)*(vec3(1.)-overhead);
}
result=irradiance*mix(rgb,vec3(0),metallic)+sunVisible(pos,N,sundir)*light(sun*lightWaterPath(pos,pos-80.*sundir),sundir,rgb,V,N);''')
if __name__=='__main__':
 import sys
 apply(sys.argv[1])
