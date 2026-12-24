#version 330 core
/* DAYLIGHT_VISIBILITY */
// Original analytical sky and water. An environment reflection, not a screen-space object reflection.
uniform float cameraFarM;uniform vec3 eye, ahead, right_axis, up_axis;
uniform float tan_half, aspect, seconds;
uniform vec3 poolLight;uniform int poolLightOn;
uniform int lagoonOptics;uniform int spectrum;uniform int shoalTransport;uniform sampler2D waterBank;
uniform int marineHorizon,zone,airMode,boundedCanal;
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
// 0 = original, 1 = opaque backdrop, 2 = bounded water over completed opaque color.
uniform int waterPass, opaqueReady,planarReady;
uniform sampler2D mirroredWorld;
uniform sampler2D opaqueColor, opaqueDepth;
bool inCanal(vec2 p) {
    p.x-=canalCurve*p.y*p.y;
    return all(greaterThanEqual(p,canalMin.xz)) && all(lessThanEqual(p,canalMax.xz));
}
vec3 cameraRay(vec2 p) {
    vec2 ndc=p*2.-1.;
    return normalize(ahead+ndc.x*aspect*tan_half*right_axis+ndc.y*tan_half*up_axis);
}
bool submerged(vec2 uvp,float plane,out vec3 p) {
    if(any(lessThan(uvp,vec2(0))) || any(greaterThanEqual(uvp,vec2(1))))return false;
    vec2 dims=vec2(textureSize(opaqueDepth,0));
    vec2 sourceUV=(floor(uvp*dims)+.5)/dims;
    float z=texture(opaqueDepth,sourceUV).r;
    // Sky is never a fake seabed; out-of-screen samples never clamp to shore.
    if(z>0.99999)return false;
    float vz=(.04*cameraFarM)/max(cameraFarM-z*(cameraFarM-.04),.04);
    vec3 d=cameraRay(sourceUV);
    p=eye+d*(vz/max(dot(d,ahead),.001));
    float dep=plane-p.y;
    return dep>.015 && dep<2.5 && inCanal(p.xz);
}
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
// Animated refracted-sun bundle focusing on the receiver, with finite footprint.
uniform sampler2D waveRadiance;
vec3 spectrumSample(vec2 uv,int frame){
  frame=frame%24;ivec2 cell=ivec2(frame%6,frame/6+4*(spectrum-1));
  vec2 v=vec2(cell*98)+1.+fract(uv)*96.;return texture(waterBank,v/vec2(588.,1960.)).rgb;
}
vec3 bankPhase(vec2 uv,float t){
  float ft=mod(t,24.);int f=int(floor(ft));vec3 a=spectrumSample(uv,f),b=spectrumSample(uv,(f+1)%24);
  vec3 v=mix(a,b,fract(ft));return vec3((v.rg-.5)/.68,exp2(2.9*v.b)-1.);
}
vec3 bankResult(vec2 p,float tm){
  float span=spectrum==1?3.20:spectrum==2?4.8:spectrum==3?2.65:spectrum==4?2.85:9.4;
  float tempo=spectrum==1?5.55:spectrum==2?3.77:spectrum==3?8.65:spectrum==4?1.41:2.25;
  vec2 drift=spectrum==1?vec2(.014,.107):spectrum==5?vec2(.053,-.028):vec2(.004,-.003);
  vec2 u=(p+tm*drift)/span;
  u+=.052*vec2(sin(u.y*1.12+.36*cos(u.x*1.37)),cos(u.x*1.01+.51*sin(u.y*.92)));
  mat2 orient=mat2(.866,.50,-.5,.866);
  vec3 a=bankPhase(u,tm*tempo),b=bankPhase(orient*u*1.43+.29,tm*tempo*1.19+9.);
  b.xy=transpose(orient)*b.xy;
  return a*.72+b*.28;
}
float photonTile(vec2 uv,int fr){
  fr=fr%32;ivec2 cell=ivec2(fr%8,fr/8);
  vec2 atlas=(vec2(cell*194)+vec2(1.)+fract(uv)*192.)/vec2(1552.,776.);
  return exp2(3.35*texture(waveRadiance,atlas).r)-1.;
}
float photonFlux(vec2 u,float t){
 float p=mod(t,32.);int f=int(floor(p));return mix(photonTile(u,f),photonTile(u,(f+1)%32),fract(p));
}
vec3 liveWaveJacobian(vec2 p,float dep){
 if(waveEnabled==0 || poolLightOn==0 || dep<.075)return vec3(0.,0.,1.);
 vec2 straight=vec2(p.x-canalCurve*p.y*p.y,p.y);
 if(any(lessThanEqual(straight,waveMin.xz))||any(greaterThanEqual(straight,waveMax.xz)))return vec3(0.,0.,1.);
 vec2 h=(waveMax.xz-waveMin.xz)/(vec2(textureSize(waveField,0))-1.);h=max(h,vec2(.035));
 float c=physicalElevation(p);float xp=physicalElevation(p+vec2(h.x,0.)),xm=physicalElevation(p-vec2(h.x,0.));
 float zp=physicalElevation(p+vec2(0.,h.y)),zm=physicalElevation(p-vec2(0.,h.y));
 vec2 slope=vec2(xp-xm,zp-zm)/(2.*h);vec2 curvature=(vec2(xp+xm,zp+zm)-2.*c)/(h*h);
 float mixed=(physicalElevation(p+h)-physicalElevation(p+vec2(-h.x,h.y))-physicalElevation(p+vec2(h.x,-h.y))+physicalElevation(p-h))/(4.*h.x*h.y);
 // Near-normal Snell Jacobian of a *live*, bounded height field onto the submerged receiver.
 float k=.2498*clamp(dep,0.,1.7);vec2 diag=vec2(1.)+k*curvature;
 float det=abs(diag.x*diag.y-k*k*mixed*mixed);return vec3(slope*k,clamp(1./max(.25,det),.64,1.55));
}
float blurredFlux(vec2 uv,float tm){
 return .34*photonFlux(uv,tm)+.165*(photonFlux(uv+vec2(.023,.012),tm)+photonFlux(uv-vec2(.023,.012),tm)+photonFlux(uv+vec2(-.011,.020),tm)+photonFlux(uv-vec2(-.011,.020),tm));
}
float causticFocus(vec2 receiver,float dep,float tm,float a,float foot){
 // Offline forward Snell transport with conserved photon flux onto actual depth receiver.
 // Vary phase/scale and orientation of the light field to avoid obvious repeated tiles.
 vec2 warp=.063*vec2(sin(receiver.y*1.29+receiver.x*.36),cos(receiver.x*1.73-receiver.y*.39));
 vec2 p=receiver+warp+vec2(-.13,-.18)*dep;
 float flux=.76*photonFlux(p*.72,tm*7.2)+.24*photonFlux(mat2(.8,.6,-.6,.8)*p*1.39+.37,tm*8.2+11.);
 if(spectrum>0){
   vec3 wv=bankResult(receiver+vec2(-.18,-.22)*dep,tm/.72);
   float gain=spectrum==2?1.49:spectrum==3?1.68:spectrum==4?1.30:spectrum==5?.48:1.35;
   return max(.24,1.+(wv.z-1.)*gain*clamp(.24+a,0.,1.)*(1.-smoothstep(.10,.47,foot)));
 }
 if(poolLightOn!=0){
   float freq=clamp(poolLight.z,.11,.75);
   flux=.65*blurredFlux(mat2(.93,.37,-.37,.93)*p*freq,tm*4.4)+.35*blurredFlux(mat2(.71,-.71,.71,.71)*p*freq*1.67+vec2(.34,.12),tm*6.+7.);
 }
 float strength=clamp(a*1.21,0.,1.)*smoothstep(.04,.45,dep)*(1.-smoothstep(.016,.12,foot));
 return mix(1.,flux,strength);
}
uniform int stripCount;uniform vec3 stripA[8],stripB[8],stripColor[8],stripParams[8],stripFace[8];
vec3 lineGlints(vec3 p,vec3 R,float blur){
 if(dayOn==0)return vec3(0.);vec3 c=vec3(0.);
 for(int i=0;i<stripCount;i++){
  vec3 s=stripB[i]-stripA[i],q=stripA[i]-p;
  vec3 side=s-R*dot(s,R),perp=q-R*dot(q,R);float along=clamp(-dot(perp,side)/max(.00001,dot(side,side)),0.,1.);
  vec3 L=q+along*s;float dst=length(L),ang=length(normalize(L)-R);
  float w=stripParams[i].x/max(.30,dst),x=max(0.,ang-w)/blur;
  float window=stripParams[i].z>0.?pow(clamp(1.-pow(dst/stripParams[i].z,4.),0.,1.),2.):1.;
  if(dot(stripFace[i],stripFace[i])>.000001)window*=.08+.92*pow(max(0.,dot(-L/max(.0001,dst),normalize(stripFace[i]))),.72);
  c+=window*stripColor[i]*stripParams[i].y*(.29*exp(-.5*x*x))*clamp(w/blur,.1,1.)*max(0.,R.y);
 }return c;
}
vec3 lineIrradiance(vec3 p){
  vec3 E=vec3(0.);if(dayOn==0)return E;
  for(int i=0;i<stripCount;i++){
    vec3 s=stripB[i]-stripA[i],delta=stripA[i]-p;
    float len=length(s);if(len<.001)continue;vec3 u=s/len;
    float z0=dot(delta,u),z1=z0+len;vec3 q=delta-z0*u;
    float den=dot(q,q)+stripParams[i].x*stripParams[i].x;
    // Integral of projected radiance from a tube of finite radius and length.
    float factor=z1*inversesqrt(den+z1*z1)-z0*inversesqrt(den+z0*z0);
    float height=max(0.,q.y);float e=height*factor*stripParams[i].x/den;
    float dst=length(delta+clamp(-z0,0.,len)*u);
    float window=stripParams[i].z>0.?pow(clamp(1.-pow(dst/stripParams[i].z,4.),0.,1.),2.):1.;
    if(dot(stripFace[i],stripFace[i])>.000001)window*=.08+.92*pow(max(0.,dot(-(delta+clamp(-z0,0.,len)*u)/max(.0001,dst),normalize(stripFace[i]))),.72);
    E+=window*stripColor[i]*stripParams[i].y*e;
  }return E;
}
// Estimate the blocked *sky* fraction around this actual receiver, not fixed ambient stripes.
float occludedSky(vec2 uv0,vec3 hit,float vz){
 if(opaqueReady==0)return 0.;
 const vec2 dirs[8]=vec2[](vec2(.93,.37),vec2(.30,.95),vec2(-.30,.95),vec2(-.95,.31),
  vec2(-.92,-.39),vec2(-.39,-.92),vec2(.33,-.94),vec2(.95,-.30));
 float blocker=0.;vec2 unclamped=1./vec2(max(1.,aspect),1.);
 for(int i=0;i<8;i++){
   float sectorMax=0.;
   for(int j=0;j<2;j++){
     float range=shoalTransport!=0?(j==0?.85:2.10):(j==0?.39:1.05);
     vec2 uvp=uv0+dirs[i]*unclamped*range/(2.*tan_half*max(.25,vz));
     if(any(lessThan(uvp,vec2(0.)))||any(greaterThan(uvp,vec2(1.))))continue;
     float z=texture(opaqueDepth,uvp).r;if(z>.99999)continue;
     vec3 ray=cameraRay(uvp);vec3 p=eye+ray*((.04*cameraFarM)/((cameraFarM-(cameraFarM-.04)*z)*max(.01,dot(ray,ahead))));
     vec3 v=p-hit;float dist=length(v),height=v.y;
     float reach=shoalTransport!=0?5.05:3.2;
     if(height<.035||dist>reach)continue;
     float horizon=clamp(height/max(dist,.065),0.,1.)*(1.-smoothstep(.34,reach,dist));
     sectorMax=max(sectorMax,horizon);
   }blocker+=sectorMax;
 }
 return clamp(blocker*.34,0.,.79);
}
// Marine haze and shelf water. This very same angular/distance model is evaluated inside
// the 120m clip range AND beyond the geometry; do not introduce an image-plane horizon.
vec3 maritimeHaze(vec3 d) {
 vec3 horizontal=normalize(vec3(d.x,.0001,d.z));
 vec3 skyAtZero=sky(horizontal);
 return mix(vec3(.51,.685,.95),skyAtZero,.19);
}
vec3 seaRadiance(vec3 d,float dist) {
 float r=clamp(dist,0.,5500.);
 vec2 xz=eye.xz+r*d.xz;
 float wave=(.57*noise(xz*vec2(.052,.17)+vec2(seconds*.03,0.))
           +.43*noise(vec2(.09*xz.x+.026*xz.y,.28*xz.y)-.025*seconds));
 float w=1.-smoothstep(150.,560.,r);
 float shoal=(.4+.33*noise(xz*.024)+.27*wave)*w;
 vec3 estuary=mix(vec3(.033,.298,.42),vec3(.084,.66,.70),shoal);
 vec3 ocean=mix(estuary,vec3(.068,.272,.525),smoothstep(85.,345.,r));
 ocean+=vec3(.029,.044,.053)*(wave-.48)*w;
 float extinction=1.-exp(-.00225*r);
 return mix(ocean,maritimeHaze(d),extinction);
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
    if(waterPass==1)liquid=false;
    if(waterPass==2 && (!liquid || eye.y<=plane || d.y>=-.0001))discard;
    if(liquid && eye.y>=plane && d.y<-.0001){
      float t=(plane-eye.y)/d.y;vec3 hit=eye+t*d;
      if(waveEnabled!=0 && d.y<-.025){
          float shift=clamp(physicalElevation(hit.xz)/d.y,-.33,.33);
          float sampleDistance=max(.001,t+shift);
          shift=clamp(physicalElevation((eye+sampleDistance*d).xz)/d.y,-.33,.33);
          t=max(.001,t+shift);hit=eye+t*d;
      }
      float viewDepth=dot(d,ahead)*t;
      if(waterPass==2 && (!inCanal(hit.xz)||viewDepth<=.04||viewDepth>=cameraFarM))discard;
      vec2 q=hit.xz;
      // Estimated metres covered by a projected pixel; the grazing case needs the most filtering.
      float footprint=2.*tan_half*airInvHeight*t/max(-d.y,.025);
      float fine=airMode==0?1.:1.-smoothstep(.045,.18,footprint);
      float coarse=airMode==0?1.:1.-smoothstep(.14,.55,footprint);
      float sx=.065*cos(2.4*q.x+.7*q.y+seconds*.9)*coarse;
      float sz=.057*cos(2.5*q.y+seconds*1.23)*coarse;
      if(airMode!=1 && fine>0.){sx+=.022*cos(6.2*q.y-seconds*1.6)*fine;sz+=.018*cos(6.6*q.x+seconds)*fine;}
      if(airMode!=0){sx*=waveScale;sz*=waveScale;}
      if(spectrum>0 && waterPass==2 && planarReady!=0){
         vec3 wv=bankResult(q,seconds);float w=waveScale*mix(.77,1.,float(spectrum==5));
         sx=mix(sx,-wv.x*w,coarse*.87);sz=mix(sz,-wv.y*w,coarse*.87);
         if(shoalTransport!=0){sx*=.51;sz*=.51;}
      }
      if(waveEnabled!=0){
         vec2 dims=vec2(textureSize(waveField,0));
         vec2 step=(waveMax.xz-waveMin.xz)/(dims-1.);
         float hx=(physicalElevation(q+vec2(step.x,0))-physicalElevation(q-vec2(step.x,0)))/(2.*step.x);
         float hz=(physicalElevation(q+vec2(0,step.y))-physicalElevation(q-vec2(0,step.y)))/(2.*step.y);
         sx-=clamp(hx,-2.,2.);sz-=clamp(hz,-2.,2.);
      }
      if(spectrum==0 && waterPass==2 && planarReady!=0){
        float t0=seconds*.44,a=noise(q*.85+vec2(t0*.36,0.)),b=noise(q.yx*1.33+vec2(0.,t0*.21));
        sx+=.053*waveScale*coarse*cos(dot(q,vec2(2.6,1.3))+a*5.+t0);
        sz+=.046*waveScale*coarse*sin(dot(q,vec2(-.8,3.2))+b*4.+t0*.91);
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
      if(waterPass==2 && opaqueReady!=0) {
        vec3 p;
        if(submerged(uv,plane,p) && dot(p-hit,ahead)>.015) {
          // Bounded screen-space transmission bent by the actual wave normal.
          // Keep foreground and off-screen/above-water samples out of the pond.
          float dep=plane-p.y;
          vec2 pixels=1./vec2(textureSize(opaqueDepth,0));
          vec3 slope=n-vec3(0.,1.,0.);
          vec2 offsetPx=clamp(vec2(dot(slope,right_axis),dot(slope,up_axis))*(-45.*dep),vec2(-6),vec2(6));
          vec2 qUV=uv+offsetPx*pixels;
          vec3 bent;
          if(!submerged(qUV,plane,bent) || dot(bent-hit,ahead)<.015 || abs((plane-bent.y)-dep)>.45)qUV=uv;
          vec3 bed=texture(opaqueColor,qUV).rgb;
          vec3 transmission=mix(water,bed,exp(-max(dep,.02)*vec3(.56,.28,.19)));
          color=mix(color,transmission,.93*(1.-fres));
        }
      }
      if(waterPass==2 && planarReady!=0){
        float width=canalMax.x-canalMin.x,ux=q.x-canalCurve*q.y*q.y;
        float shore=min(min(ux-canalMin.x,canalMax.x-ux),min(q.y-canalMin.z,canalMax.z-q.y));
        float dep=mix(.32,min(2.2,.45+width*.25),smoothstep(.0,min(2.,width*.45),max(0.,shore)));
        vec3 T=refract(d,n,.75019);
        vec2 bedPos=hit.xz+T.xz*(dep/max(.2,-T.y));vec3 aqua=water,under;
        vec3 bedRGB=mix(aqua*.65+vec3(.01,.04,.035),sqrt(max(vec3(0.),aqua))*.83+vec3(.075,.08,.055),.42+.5*noise(bedPos*.88));
        if(opaqueReady!=0 && submerged(uv,plane,under) && dot(under-hit,ahead)>.012){
          dep=clamp(plane-under.y,.015,lagoonOptics!=0?16.:2.5);vec2 dim=vec2(textureSize(opaqueDepth,0));vec3 sl=n-vec3(0.,1.,0.);
          vec2 warped=uv+clamp(vec2(dot(sl,right_axis),dot(sl,up_axis))*(-40.*dep),vec2(-8.),vec2(8.))/dim;vec3 p;
          if(!submerged(warped,plane,p)||dot(p-hit,ahead)<.015||abs(plane-p.y-dep)>.40){warped=uv;p=under;}
          bedRGB=texture(opaqueColor,warped).rgb;bedPos=p.xz;
        }
        vec3 wakeJ=liveWaveJacobian(hit.xz,dep);
        float focus=causticFocus(bedPos-wakeJ.xy,dep,seconds*.72,waveScale,footprint)*wakeJ.z;
        vec3 irradiated=clamp(bedRGB*(.48+.33*min(2.8,focus))+
            sqrt(max(bedRGB,vec3(0.)))*vec3(.30,.38,.40)*max(0.,focus-.92),0.,1.);
        vec3 tr=exp(-dep/max(.53,-T.y)*vec3(.84,.28,.16));
        float bedLightVisibility=sunVisible(vec3(bedPos.x,plane-dep,bedPos.y),vec3(0.,1.,0.),sunDirectionShadow);
        irradiated*=mix(vec3(.32,.47,.54),vec3(1.),bedLightVisibility);
        vec3 bed=mix(aqua*.67,irradiated,tr);
        if(poolLightOn!=0){
          // The point sample is 8-bit sRGB from the opaque render. Accumulate source light
          // and wavelength-dependent water-scattered light in linear light before encoding.
          float dpath=dep/max(.42,-T.y);
          float bedFrac=smoothstep(.16,.59,dep);
          vec3 transmit=exp(-dpath*vec3(spectrum==2?2.09:1.55,.89,.51));float vis=bedLightVisibility;
          vec3 diffuse=pow(max(bedRGB,vec3(.0)),vec3(2.2));
          float flux=max(.0,focus);
          float direct=dayOn!=0&&dayParams.x>.01?clamp((vis-1.+dayParams.x)/dayParams.x,0.,1.):1.;
          float envOcc=occludedSky(uv,hit,viewDepth);
          float shaft=direct*(1.-.30*envOcc);
          float envLight=(.45+.55*sqrt(direct))*(1.-envOcc*.94);
          vec3 areaLight=lineIrradiance(vec3(bedPos.x,plane-dep,bedPos.y));
          float area=min(1.4,dot(areaLight,vec3(.22,.67,.11)))*(1.-.75*envOcc);
          // Actual luminaires can refract light in a covered aquarium even where the sun is occluded.
          shaft=clamp(shaft+area*.52,0.,1.16);
          envLight=min(1.14,envLight+area*.38);
          float luma=dot(bedRGB,vec3(.22,.67,.11));
          float bedBounce=mix(.48,.99,smoothstep(.21,.72,luma));
          float diffuseAlbedo=clamp(dot(diffuse,vec3(.23,.63,.14)),0.,1.);
          // Dark algae / submerged stone absorb focused sunlight; actual reflected highlights remain independent.
          if(spectrum==1)bedBounce=.027+.973*smoothstep(.035,.61,diffuseAlbedo);
          // Shadowed patches retain diffuse over-sky illumination; geometry attenuates the direct beam only.
          vec3 lit=diffuse*(.45*envLight+.44*poolLight.x*flux*shaft);
          float patch=blurredFlux((bedPos-wakeJ.xy)*.12+vec2(.15,.48),seconds*2.17);
          // Retain only the focal excess above diffuse hemispherical irradiance,
          // attenuated through the medium and modulated by longer wave groups.
          if(spectrum!=0)patch=bankResult((bedPos-wakeJ.xy)*.59+vec2(.33,-.78),seconds*.92).z;
          float coherence=mix(.14,.83,smoothstep(.68,1.36,patch))*exp(-max(0.,dep-.58)*.84);
          if(marineHorizon!=0)coherence*=exp(-max(0.,t-9.)*.025);
          float bright=max(0.,flux-.82);
          lit+=vec3(.53,.80,.96)*bright*poolLight.x*shaft*bedBounce*(.28+.62*bedFrac)*coherence;
          vec3 scatter=waterColor*vec3(.68,1.32,1.82)*poolLight.y*envLight;
          if(spectrum==1){
           float openWater=.052+.085*sqrt(direct); // small intrinsic single-scatter source in clear water
           float secondary=.96*pow(smoothstep(.055,.52,diffuseAlbedo),1.26); // re-illumination off pale limestone
           scatter*=clamp(openWater+secondary,.05,1.04);
          }
          // A second, shallow focal plane accumulates white direct light before red has been absorbed.
          // Low-frequency wave groups modulate the concentration, unlike a flat additive white overlay.
          vec2 pathMid=mix(hit.xz,bedPos,.49);float group=blurredFlux(pathMid*.089+vec2(.11,.56),seconds*2.);
          vec2 swept=pathMid*(poolLight.z*.77)+vec2(.72,.42),flow=normalize(vec2(.36,.94));
          // A finite light source broadens tangential caustic bands; still samples the solver's photon field.
          float upper=.50*blurredFlux(swept,seconds*3.48)+.25*(photonFlux(swept-flow*.029,seconds*3.48)+photonFlux(swept+flow*.029,seconds*3.48));
          if(spectrum!=0){
            // Multi-depth, finite-source radiance bank, not the focused point-source mesh.
            group=bankResult(pathMid*.49+vec2(.7,1.),seconds*.9).z;
            upper=bankResult(pathMid+vec2(.17,.24)-wakeJ.xy,seconds).z*wakeJ.z;
          }
          float concentrated=max(0.,(upper*.61+group*.39)-1.06);
          vec3 beamTrans=exp(-.21*dpath*vec3(1.55,.89,.51));
          vec3 mediumSun=vec3(1.,.96,.88)*beamTrans*concentrated*.79*poolLight.x*shaft*bedFrac*(.24+.76*coherence);
          if(spectrum==1)mediumSun*=.12+.88*bedBounce;
          vec3 radiance=lit*transmit+scatter*(1.-transmit)+mediumSun;
          if(spectrum>0 && spectrum<5){
            // Sun-visible packets on the shallow and deep receiver intersect only locally.
            // These *disconnected* deposits use normals and radiance from this water body.
            vec3 packet=bankResult(bedPos*.62-wakeJ.xy+vec2(.51,-.38),seconds*.86);
            vec3 finePacket=bankResult(bedPos*2.18-wakeJ.xy+vec2(-.09,.49),seconds*1.31);
            float coarsePacket=smoothstep(.79,1.23,packet.z);
            float convergence=clamp((finePacket.z-1.)*3.5,0.,1.4);
            float gain=spectrum==1?.39:spectrum==2?.90:spectrum==3?.60:.75;
            float beam=coarsePacket*convergence*bedFrac*shaft*gain*exp(-.34*dep);
            radiance+=vec3(.90,.96,1.05)*beam*(spectrum==1?(.07+.93*bedBounce):1.);
            if(spectrum==2||spectrum==4){
              float calm=1.-smoothstep(.79,1.05,packet.z);
              radiance*=vec3(1.)-calm*(vec3(.49,.39,.25))*(1.-convergence*.24);
            }
          }
          if(lagoonOptics!=0){
            // Shore-bank distance is represented by ACTUAL three-dimensional bathymetric terrain,
            // not a UV mask on the image. Wavelength-selective attenuation of the segment from
            // water surface to receiver allows warm limestone to show in the shallows.
            vec3 dlin=pow(clamp(bedRGB,0.,1.),vec3(2.2));
            vec3 beam=exp(-min(35.,dpath+dep/max(.30,abs(sunDirectionShadow.y)))*vec3(2.55,.52,.34));
            vec3 scatter=(waterColor*vec3(.04,1.30,1.32))*(.67+.33*sqrt(direct));
            float footprintWeight=1.-smoothstep(.045,.53,footprint);
            vec3 p1=bankResult(bedPos*.23,seconds*.34),p2=bankResult(bedPos*.46+vec2(1.7,-.4),seconds*.63);
            float crossed=clamp((p1.z-.66)*(p2.z-.55),0.,1.8);
            dlin*=.71+direct*(.39+1.38*footprintWeight*crossed)*exp(-.071*dep);
            // Turbidity yields a predominantly saturated out-scattering path away from shore.
            // Integrate the actual initial solution in long deep paths; chromatic bed detail and
            // unresolved glints survive in the other component, especially on the shallow shelf.
            vec3 localWater=dlin*beam+scatter*(1.-beam);
            radiance=mix(radiance,localWater,.53+.23*exp(-dep));
          }
          if(shoalTransport!=0){
            // Resolve a finite-radius diffuse source in a lightly scattering water column.
            // Evaluate the spatially and temporally advected photon bank at the refraction
            // receiver, integrating separate oriented bundles rather than drawing wave lines.
            // This is not an extra surface: live moving-object field + exact submerged depths,
            // diffuse bed color, SSP visibility, dynamic shadows and optical path survive.
            vec2 p=bedPos-wakeJ.xy;
            mat2 rot=mat2(.62,-.7846,.7846,.62);
            float swellTime=seconds*(spectrum==4?.95:.29);
            float f1=bankResult(p*1.58,swellTime*.93).z;
            float f2=bankResult(rot*p*1.97+vec2(.29,.62),swellTime*1.13+.36).z;
            float f3=bankResult(p*.68+vec2(-.48,.64),swellTime*.71).z;
            float crossFocus=smoothstep(.77,1.44,f1)*smoothstep(.77,1.38,f2)*wakeJ.z;
            float packet=smoothstep(.73,1.56,f3);
            float softCaustic=(.014+.986*crossFocus)*(.03+.97*packet);
            // Separate anisotropic extinction from the inscatter color. Colored bed, rocks 
            // and fish retain contrast at shallow depths; no radiance crosses a dry silhouette.
            vec3 trans=exp(-dpath*(spectrum==2?vec3(1.86,.76,.53):vec3(3.62,.87,.57)));
            // Approximate the larger angular source of the diffuse sky and the
            // refraction through the finite liquid depth at a shadow edge. Depth map,
            // world-space receiver coordinates and metres: changing sun/geometry moves it.
            float radius=.11+.30*dep;
            vec3 recv=vec3(bedPos.x,plane-dep,bedPos.y);float gvis=0.;
            for(int j=0;j<4;j++){
              vec2 off=vec2((j&1)==0?-.83:.83,(j&2)==0?-.56:.56)*radius;
              gvis+=sunVisible(recv+vec3(off.x,0.,off.y),vec3(0.,1.,0.),sunDirectionShadow)*.25;
            }
            float broad=dayOn!=0&&dayParams.x>.01?clamp((gvis-1.+dayParams.x)/dayParams.x,0.,1.):1.;
            shaft=mix(shaft,clamp(broad*(1.-.3*envOcc)+area*.52,0.,1.16),.70);
            float diffuseAccess=(.30+.70*sqrt(broad))*(1.-.91*envOcc);
            vec3 amb=(waterColor*vec3(.36,.78,1.07))*(.45+.55*poolLight.y)*diffuseAccess;
            vec3 directBed=diffuse*(.56*diffuseAccess+.44*shaft);
            vec3 forwardScatter=vec3(.67,.95,1.)*poolLight.x*shaft*softCaustic
                               *(.11+.89*bedFrac)*(.65+.35*bedBounce)*1.08;
            // Multidirectional, attenuated sky patches brighten only the uncovered optical path.
            float beamGate=smoothstep(.40,.95,shaft)*(1.-smoothstep(.15,.72,envOcc));
            float spectralCross=smoothstep(.45,1.35,(f1+f2)*.58)*smoothstep(.63,1.51,f3);
            vec3 skyScatter=vec3(.92,.97,1.)*poolLight.x*.43*beamGate*bedFrac*spectralCross;
            vec3 skyShade=poolLight.y*vec3(.004,.20,.16)*(.46+.54*crossFocus)
                         *bedFrac*(1.-smoothstep(.06,.82,shaft))*(1.-.83*envOcc);
            // High-frequency folds are sampled from the existing refracted-ray footprint,
            // independently of its low-frequency energy. Preserve only broken, resolved
            // folds on real shallow receivers. Jacobi / depth correction preserves
            // causal response to an entering moving object and projects to the floor.
            vec2 receiver=(bedPos-wakeJ.xy)*(.59+.13*dep);
            receiver+=.067*vec2(f1-1.,f2-1.);float photon=photonFlux(receiver,seconds*3.20)*wakeJ.z;
            float openFold=smoothstep(.81,1.44,f3)*(.35+.65*smoothstep(.66,1.17,f2));
            float aliasGuard=1.-smoothstep(.022,.105,footprint);
            // Shorter capillary wave packets occupy a different angular band. Disperse 
            // their caustics within the broad illuminated patches, not the solver's height.
            vec2 fineUV=rot*(bedPos-wakeJ.xy)*1.26+receiver*.085;
            float q=photonFlux(fineUV,seconds*4.40)*wakeJ.z;
            float thin=smoothstep(1.18,2.55,q);
            float fold=(smoothstep(1.11,2.51,photon)*.42+thin*(spectrum==4?1.45:.88))*(.22+.78*openFold)*aliasGuard;
            vec3 mediumWhite=spectrum==2?vec3(.91,.99,1.):vec3(.42,.89,.92);
            float realSun=clamp(.14+.86*shaft,0.,1.);float nearBed=bedFrac*exp(-.38*max(0.,dep-.45));
            float capGain=spectrum==4?.55:.87;
            vec3 fineMesh=mediumWhite*poolLight.x*capGain*realSun*nearBed*fold;
            vec3 chroma=spectrum==2?vec3(1.):vec3(.49,.91,.97);
            radiance=directBed*trans+amb*(1.-trans)+(forwardScatter+skyScatter)*chroma+skyShade+fineMesh;
          }
          vec3 shoulder=vec3(.82)+.18*(vec3(1.)-exp(-max(radiance-.82,vec3(0.))*4.6));
          radiance=mix(radiance,shoulder,step(vec3(.82),radiance));
          bed=pow(max(vec3(0.),radiance),vec3(.45455));
        }
        vec3 reflectedScene=reflected;
        vec3 delta=refl-reflect(d,vec3(0.,1.,0.));
        vec2 px=vec2(-dot(delta,right_axis),dot(delta,vec3(up_axis.x,-up_axis.y,up_axis.z)));
        vec2 ruv=vec2(1.-uv.x,uv.y)+clamp(px*vec2(.13/aspect,.13),vec2(-.065),vec2(.065));
        if(all(greaterThan(ruv,vec2(0.)))&&all(lessThan(ruv,vec2(1.)))){
          vec4 geo=texture(mirroredWorld,ruv);float e=smoothstep(0.,.015,min(min(ruv.x,ruv.y),min(1.-ruv.x,1.-ruv.y)));
          reflectedScene=reflected*(1.-geo.a*e)+geo.rgb*e;
        }
        float vdn=clamp(dot(-d,n),0.,1.);float fw=.02037+.97963*pow(1.-vdn,5.);
        color=mix(bed,reflectedScene,fw);
        if(poolLightOn!=0){
          vec3 L=normalize(-sunDirectionShadow);float dref=clamp(dot(refl,L),0.,1.);
          vec3 dx=dFdx(n),dy=dFdy(n);float rough=.115+min(.12,(length(dx)+length(dy))*.28);
          float exponent=2./(rough*rough);
          float reflectedSun=pow(dref,exponent)+.32*pow(dref,exponent*.19);
          if(spectrum!=0){
            float wetRough=spectrum==3?.13:spectrum==5?.19:.10;
            color+=lineGlints(hit,refl,wetRough)*(.17+.49*fw)*(spectrum==3?.31:1.);
          }
          float beam=sunVisible(hit,n,sunDirectionShadow)*reflectedSun;
          if(spectrum!=0){
            // Solar disc viewed through unresolved capillary microfacets: sharp flecks rather
            // than hard clipping an entire patch to RGB(255,255,255).
            vec2 cap=bankResult(hit.xz*2.46+vec2(.61,-.27),seconds*1.37).xy;
            vec3 micro=normalize(n+vec3(-cap.x,0.,-cap.y)*(.24*waveScale));
            float ang=clamp(dot(reflect(d,micro),L),0.,1.);
            float fineDisc=pow(ang,exponent*2.6);
            float incoming=clamp(sunVisible(hit,n,sunDirectionShadow),0.,1.);
            float weight=(.27*fineDisc+.15*reflectedSun)*incoming;
            color=mix(color,vec3(1.,.995,.97),clamp(weight,0.,.45));
          }else{color+=vec3(.97,1.,1.)*min(.82,beam*1.7);}
        }
        float gloss=pow(max(0.,dot(refl,normalize(vec3(-.52,.38,-.7)))),210.);
        gloss*=sunVisible(hit,vec3(0.,1.,0.),sunDirectionShadow);
        if(spectrum==0)color+=vec3(1.,.91,.74)*gloss*.37;
      }
      if(marineHorizon!=0 && waterPass==2){
        vec3 sea=seaRadiance(d,t);
        if(spectrum==5){
          // True chart bounds are a simulation/render LOD boundary, not a coast. Complete
          // the transition BEFORE the near camera far plane, including grazing/oblique views.
          float edge=min(min(q.x-canalCurve*q.y*q.y-canalMin.x,canalMax.x-q.x+canalCurve*q.y*q.y),min(q.y-canalMin.z,canalMax.z-q.y));
          float distant=max(smoothstep(48.,104.,t),1.-smoothstep(.12,8.,max(0.,edge)));
          if(lagoonOptics!=0){
            // Energy in a finite solar lobe is integrated as the capillary field becomes
            // unresolved. At middle distance local facets still glitter, without painting
            // random white pixels into the horizon or borrowing the reference movie.
            vec2 xy=hit.xz;vec2 slope=bankResult(xy*.46,seconds*.72).xy*.26+bankResult(xy*1.72+vec2(.3,.75),seconds*1.17).xy*.14;
            vec3 facet=normalize(n+vec3(-slope.x,0.,-slope.y)),L=normalize(-sunDirectionShadow);
            vec3 halfV=normalize(L+normalize(-d));vec2 targetTilt=halfV.xz/max(.06,halfV.y);
            float var=.08+.065*smoothstep(18.,110.,t);vec2 fTilt=facet.xz/max(.15,facet.y);
            float glint=exp(-dot(fTilt-targetTilt,fTilt-targetTilt)/(2.*var));
            float wavePatch=bankResult(xy*1.35,seconds*1.05).z;
            float speckle=smoothstep(.71,1.48,wavePatch);
            float energy=glint*(.27+.73*speckle)*sunVisible(hit,n,sunDirectionShadow)*(.55+.45*pow(1.-clamp(dot(-d,facet),0.,1.),3.));
            color=mix(color,vec3(.97,.992,1.),min(.46,.47*energy));
          }
          color=mix(color,sea,distant);
        }
      }else{color=mix(color,sky(d),smoothstep(30.,95.,t));}
      ray=dot(d,ahead)*t;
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
    }else if(marineHorizon!=0 && d.y<0. && waterPass==1){
      // Far sea is sky range, so opaque islands and the finite simulated near plane still occlude it.
      float dist=(plane-eye.y)/min(-.0001,d.y);
      color=seaRadiance(d,dist);
    }else if(d.y<0.){
      color=mix(sky(vec3(d.x,0.,d.z)),vec3(.045,.105,.15),smoothstep(.01,.40,-d.y));
    }
    if(marineHorizon!=0 && waterPass==1 && d.y>=0. && d.y<.040){
      color=mix(maritimeHaze(d),color,smoothstep(0.,.040,d.y));
    }
    float near=.04,far=cameraFarM;gl_FragDepth=ray<=near?0.:min(1.,far/(far-near)-far*near/((far-near)*ray));
    frag=vec4(clamp(color,0.,1.),1.);
}
