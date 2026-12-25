#version 330 core
// Original analytical sky and water. An environment reflection, not a screen-space object reflection.
uniform float cameraFarM;uniform vec3 eye, ahead, right_axis, up_axis;
uniform float tan_half, aspect, seconds;
uniform int zone, airMode, boundedCanal;
uniform vec3 canalMin,canalMax; uniform float canalLevel,canalCurve;
uniform sampler2D waveField;uniform vec3 waveMin,waveMax;uniform int waveEnabled;
float physicalElevation(vec2 xz){
    vec2 straight=vec2(xz.x-canalCurve*xz.y*xz.y,xz.y);
    vec2 uv=(straight-waveMin.xz)/(waveMax.xz-waveMin.xz);
    if(any(lessThan(uv,vec2(0)))||any(greaterThan(uv,vec2(1))))return 0.;
    vec2 dim=vec2(textureSize(waveField,0));
    return texture(waveField,(uv*(dim-1.)+.5)/dim).r;
}
uniform vec3 hazeColor, waterColor;
uniform float hazeAmount,waveScale,airInvHeight;
in vec2 uv;
out vec4 frag;
float hash(vec2 v){return fract(sin(dot(v,vec2(57.31,213.57)))*8525.7);}
float noise(vec2 v){vec2 i=floor(v), f=fract(v);f=f*f*(3.-2.*f);return mix(mix(hash(i),hash(i+vec2(1,0)),f.x),mix(hash(i+vec2(0,1)),hash(i+1.),f.x),f.y);}
uniform vec3 skyResponse;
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
uniform sampler2D envSky; uniform int surfaceOn; uniform float skyYaw;
vec3 sky(vec3 d) {
    if(surfaceOn!=0){float a=atan(d.z,d.x)+skyYaw;
       float v=1.-asin(clamp(d.y,0.,1.))*0.6366197724;
       float sx=fract(a*.1591549431+.5);float wf=(1.-.52*v)*.0028;
         float a1=6.283185*sx*3.+v*8.,a2=6.283185*sx*7.-v*19.;
         vec2 flow=vec2((sin(a1+seconds*.46)-sin(a1))*.47+(cos(a2+seconds*.32)-cos(a2))*.25,(sin(a2+seconds*.62)-sin(a2))*.64+(cos(a1+seconds*.47)-cos(a1))*.46);
         vec2 clUV=vec2(sx,v)+wf*flow;vec3 col=texture(envSky,vec2(fract(clUV.x),clamp(clUV.y,0.,1.))).rgb;
       return skyRadiance(col,d.y);
    }
    vec3 zen[6]=vec3[6](vec3(.08,.46,.75),vec3(.14,.12,.39),vec3(.34,.37,.63),vec3(.055,.058,.19),vec3(.07,.13,.26),vec3(.08,.19,.37));
    vec3 low[6]=vec3[6](vec3(.72,.94,.87),vec3(.92,.69,.78),vec3(.99,.76,.53),vec3(.62,.43,.66),vec3(.58,.75,.80),vec3(.95,.67,.57));
    float h=max(0.,d.y);vec3 col=mix(low[zone],zen[zone],sqrt(h));
    bool story=boundedCanal!=0 && abs(canalCurve)>.000001;
    if(story){float f=smoothstep(0.0,.51,h);col=mix(vec3(.43,.62,.89),vec3(.005,.022,.29),sqrt(f));}
    vec3 sun=normalize(vec3(-.52,.38,-.7));float cosA=dot(d,sun);
    col+=vec3(.32,.23,.11)*pow(max(0.,cosA),16.);
    col=mix(col,vec3(1.,.96,.83),smoothstep(.996,.999,cosA)*.96);
    if(d.y>.025) {
       vec2 p=d.xz/(d.y+.14)*1.18+vec2(seconds*.017,0.);
       float cloud = airMode==1 ? noise(p) : .58*noise(p)+.28*noise(p*2.05)+.14*noise(p*4.1);
       float w=smoothstep(.56,.80,cloud)*smoothstep(.01,.17,d.y);
       if(story){float bill=.53*noise(p*2.5)+.26*noise(p*5.4)+.14*noise(p*12.2)+.07*noise(p*33.);w=clamp(w*.67+smoothstep(.53,.80,bill)*1.03,0.,1.)*smoothstep(.005,.10,d.y);}
       col=mix(col,mix(low[zone],vec3(.99,.985,.94),.86),w*(story?.98:(zone==3?.38:.70)));
    }
    if(airMode!=1 && (zone==3||zone==4||zone==5)){
       vec2 cell=d.xz/(.3+max(0.,d.y))*155.;
       float star=clamp((hash(floor(cell))-.984)*110.,0.,1.)*(1.-smoothstep(.035,.13,length(fract(cell)-.5)));
       // Fade sub-pixel stars using a conservative angular footprint, including reflected rays.
       float px=airInvHeight*2.*tan_half*155./max(.30,.30+max(0.,d.y));
       if(airMode!=0)star*=1.-smoothstep(.07,.34,px);
       col+=vec3(.65,.81,.91)*star*smoothstep(.03,.26,d.y);
    }
    if(airMode!=0)col=mix(col,hazeColor,0.22*hazeAmount*(1.-smoothstep(.015,.24,abs(d.y))));
    return col;
}
void main(){
    vec2 p=uv*2.-1.;vec3 d=normalize(ahead+p.x*aspect*tan_half*right_axis+p.y*tan_half*up_axis);
    vec3 color=sky(d);float plane=boundedCanal!=0?canalLevel:-.22;bool liquid=zone==0;float ray=1.e9;
    if(boundedCanal!=0){
      vec2 sampleXZ=eye.xz;
      if(eye.y>=plane && d.y<-.0001)sampleXZ+=d.xz*((plane-eye.y)/d.y);
      sampleXZ.x-=canalCurve*sampleXZ.y*sampleXZ.y;
      liquid=all(greaterThanEqual(sampleXZ,canalMin.xz)) && all(lessThanEqual(sampleXZ,canalMax.xz));
    }
    if(liquid && eye.y>=plane && d.y<-.0001){
      float t=(plane-eye.y)/d.y;vec3 hit=eye+t*d;
      if(waveEnabled!=0 && d.y<-.025){
          float shift=clamp(physicalElevation(hit.xz)/d.y,-.33,.33);
          float sampleDistance=max(.001,t+shift);
          shift=clamp(physicalElevation((eye+sampleDistance*d).xz)/d.y,-.33,.33);
          t=max(.001,t+shift);hit=eye+t*d;
      }
      vec2 q=hit.xz;
      // Estimated metres covered by a projected pixel; the grazing case needs the most filtering.
      float footprint=2.*tan_half*airInvHeight*t/max(-d.y,.025);
      float fine=airMode==0?1.:1.-smoothstep(.045,.18,footprint);
      float coarse=airMode==0?1.:1.-smoothstep(.14,.55,footprint);
      float sx=.065*cos(2.4*q.x+.7*q.y+seconds*.9)*coarse;
      float sz=.057*cos(2.5*q.y+seconds*1.23)*coarse;
      if(airMode!=1 && fine>0.){sx+=.022*cos(6.2*q.y-seconds*1.6)*fine;sz+=.018*cos(6.6*q.x+seconds)*fine;}
      if(airMode!=0){sx*=waveScale;sz*=waveScale;}
      if(waveEnabled!=0){
         vec2 dims=vec2(textureSize(waveField,0));
         vec2 step=(waveMax.xz-waveMin.xz)/(dims-1.);
         float hx=(physicalElevation(q+vec2(step.x,0))-physicalElevation(q-vec2(step.x,0)))/(2.*step.x);
         float hz=(physicalElevation(q+vec2(0,step.y))-physicalElevation(q-vec2(0,step.y)))/(2.*step.y);
         sx-=clamp(hx,-2.,2.);sz-=clamp(hz,-2.,2.);
      }
      vec3 n=normalize(vec3(sx,1.,sz));vec3 refl=reflect(d,n);
      float fres=.12+.78*pow(1.-clamp(dot(-d,n),0.,1.),3.);
      float ribbon=0.;
      if(airMode!=1 && fine>0.)ribbon=pow(max(0.,sin(q.y*4.+sin(q.x*2.+seconds)*1.8+seconds)),18.)*fine;
      vec3 water=airMode==0?vec3(.05,.58,.56):waterColor;
      vec3 reflected=airMode==1?mix(hazeColor,vec3(.12,.40,.56),clamp(refl.y,0.,1.)):sky(refl);
      color=mix(water+ribbon*.08*(airMode==0?1.:waveScale),reflected,fres);
      color+=vec3(1.,.91,.64)*pow(max(0.,dot(refl,normalize(vec3(-.52,.38,-.7)))),95.)*.72;
      if(boundedCanal!=0 && abs(canalCurve)>.000001){
         float foam=pow(.5+.5*sin(q.x*17.2+sin(q.y*10.0+seconds*1.4))*cos(q.y*13.2+cos(q.x*11.3-seconds*.6)),4.);
         float spark=pow(.5+.5*sin(q.y*25.2+sin(q.x*22.1+seconds*1.3)),21.);
         float moving=foam*(1.-smoothstep(.03,.28,footprint))*mix(.23,.78,noise(q*.94));
         float depth=smoothstep(.0,.38,min(q.x-canalCurve*q.y*q.y-canalMin.x,canalMax.x-q.x+canalCurve*q.y*q.y));
         color=mix(color*.49,color*1.19,depth)+vec3(.53,.88,.92)*(moving*.79+spark*.21*fine);
      }
      color=mix(color,sky(d),smoothstep(30.,95.,t));ray=dot(d,ahead)*t;
    }else if(liquid && eye.y<plane){
      float caustic=pow(.5+.5*sin(d.x*19.+seconds)*sin(d.z*17.-seconds*.62),8.);
      float caustic2=pow(.5+.5*cos(d.x*13.-seconds*.7)*sin((d.z+d.x)*15.+seconds*.45),10.);
      float depth=clamp(1.-(eye.y-(-2.4))*0.28,0.2,1.);
      color=mix(vec3(.014,.14,.22),vec3(.09,.62,.62),clamp(d.y+.42,0.,1.))*depth+(caustic*.08+caustic2*.04)*(airMode==0?1.:waveScale);
      if(airMode!=0)color=mix(color,waterColor*.55,.14);
      if(d.y>.08){
        float snell=smoothstep(.08,.55,d.y);
        color=mix(color,vec3(.42,.88,.84),snell*.32);
      }
    }else if(zone==5 && d.y<0.){
      float mist=exp(-max(0.,-d.y)*11.);
      float band=0.5+0.5*sin(d.x*6.+seconds*.15);
      color=mix(vec3(.06,.10,.19),mix(sky(vec3(d.x,0.,d.z)),vec3(.88,.66,.58),.22+band*.08),mist);
    }else if(d.y<0.){
      color=mix(sky(vec3(d.x,0.,d.z)),vec3(.045,.105,.15),smoothstep(.01,.40,-d.y));
    }
    float near=.04,far=cameraFarM;gl_FragDepth=ray<=near?0.:min(1.,far/(far-near)-far*near/((far-near)*ray));
    frag=vec4(clamp(color,0.,1.),1.);
}
