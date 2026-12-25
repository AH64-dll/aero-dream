// Camera-independent cloud/weather authoring tool, in kilometres. Original computational volumetric medium.
// Optical density is integrated toward the sun and viewer, not drawn with 2D sprites.
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstdint>
#include <vector>
#include <algorithm>
#include <random>
struct V{float x,y,z;V operator+(V o)const{return{x+o.x,y+o.y,z+o.z};}V operator-(V o)const{return{x-o.x,y-o.y,z-o.z};}V operator*(float s)const{return{x*s,y*s,z*s};}};
float clamp(float a,float b=0.f,float c=1.f){return std::max(b,std::min(c,a));}float smooth(float x){x=clamp(x);return x*x*(3-2*x);}float mix(float a,float b,float f){return a+(b-a)*f;}float dot(V a,V b){return a.x*b.x+a.y*b.y+a.z*b.z;}V unit(V a){return a*(1.f/std::sqrt(dot(a,a)));}float mix3(V v,float k){return (v.x+v.y+v.z)*k;}
float hash(int x,int y,int z){uint32_t n=uint32_t(x)*0x9e3779b1u+uint32_t(y)*0x85ebca6bu+uint32_t(z)*0xc2b2ae35u;n^=n>>16;n*=0x7feb352d;n^=n>>15;n*=0x846ca68b;n^=n>>16;return (n>>8)/16777215.f;}
float noise(V v){int x=floor(v.x),y=floor(v.y),z=floor(v.z);float a=smooth(v.x-x),b=smooth(v.y-y),c=smooth(v.z-z);float p[4];for(int k=0;k<2;k++)for(int j=0;j<2;j++)p[2*k+j]=mix(hash(x,y+j,z+k),hash(x+1,y+j,z+k),a);return mix(mix(p[0],p[1],b),mix(p[2],p[3],b),c);}
constexpr int N=336,NY=106;constexpr float DX=.15f,DY=.080f,LOW=-.28f;constexpr int W=2048,H=512;const float edge=(N-1)*DX*.5f;
size_t ix(int x,int y,int z){return (z*NY+y)*N+x;}struct Ball{V p,r;};std::vector<float> dens(size_t(N)*NY*N),li(dens.size());
float sample(const std::vector<float>&a,V p){float xx=(p.x+edge)/DX,yy=(p.y-LOW)/DY,zz=(p.z+edge)/DX;int x=int(floor(xx)),y=int(floor(yy)),z=int(floor(zz));if(x<0||y<0||z<0||x>=N-1||y>=NY-1||z>=N-1)return 0.f;float f=xx-x,g=yy-y,h=zz-z;return mix(mix(mix(a[ix(x,y,z)],a[ix(x+1,y,z)],f),mix(a[ix(x,y+1,z)],a[ix(x+1,y+1,z)],f),g),mix(mix(a[ix(x,y,z+1)],a[ix(x+1,y,z+1)],f),mix(a[ix(x,y+1,z+1)],a[ix(x+1,y+1,z+1)],f),g),h);}
int main(int ac,char**av){if(ac<2)return 1;std::mt19937 rng(127409);std::uniform_real_distribution<float> uni(0,1);auto R=[&](){return uni(rng);};std::vector<Ball>b;
auto family=[&](float x,float z,float rad,float top){
 float base=.45f+.20f*R(); // physically level condensation base, uneven vapor near edges
 for(int j=0;j<17;j++){float a=R()*6.283185f,rr=rad*sqrt(R());float f=exp(-1.1f*rr*rr/(rad*rad));float y0=base+top*f*(.18f+.52f*R());float r=.46f+rad*(.22f+.30f*R())*f;float X=x+rr*cos(a),Z=z+rr*sin(a);b.push_back({{X,y0,Z},{r*1.12f,r*(.69f+.27f*R()),r*.95f}});if(j%2==0){float dy=r*.58f;b.push_back({{X+.17f*r,y0+dy,Z-.07f*r},{.65f*r,.63f*r,.68f*r}});}}
};
for(int j=0;j<25;j++){float a=j*6.283185f/25.f+.14f*(R()-.5f);float rad=14+R()*9;family(cos(a)*rad,sin(a)*rad,1.4f+2.*R(),.75f+1.7f*R());}
// Signature shell: vertical convective chimney left of the main right-hand blue clearing.
 family(4.45f,-15.1f,1.82f,4.10f);family(4.65f,-15.65f,1.24f,6.15f);family(5.22f,-15.9f,.98f,7.20f);
 family(8.85f,-19.1f,2.0f,2.90f);family(-5.1f,-18.1f,2.5f,2.14f);family(-12.f,-18.3f,2.60f,2.34f);
 // Alternate viewing angles feed high glazing rather than gratuitously filling the seaward sky.
 family(-3.15f,7.5f,2.40f,7.1f);family(1.9f,6.0f,1.36f,8.65f);family(4.1f,5.5f,1.36f,6.4f);family(-2.0f,2.1f,1.22f,7.8f);
std::vector<float> sdf(dens.size(),-3.f);for(auto &o:b){
 int x0=std::max(0,int(floor((o.p.x-1.3*o.r.x+edge)/DX))),x1=std::min(N-1,int(ceil((o.p.x+1.3*o.r.x+edge)/DX)));
 int z0=std::max(0,int(floor((o.p.z-1.3*o.r.z+edge)/DX))),z1=std::min(N-1,int(ceil((o.p.z+1.3*o.r.z+edge)/DX)));
 int y0=std::max(0,int(floor((o.p.y-1.3*o.r.y-LOW)/DY))),y1=std::min(NY-1,int(ceil((o.p.y+1.3*o.r.y-LOW)/DY)));
 for(int z=z0;z<=z1;z++)for(int y=y0;y<=y1;y++)for(int x=x0;x<=x1;x++){float q=(x*DX-edge-o.p.x)/o.r.x,r=(y*DY+LOW-o.p.y)/o.r.y,s=(z*DX-edge-o.p.z)/o.r.z;float v=(1-sqrt(q*q+r*r+s*s))*std::min(o.r.x,o.r.y);auto &g=sdf[ix(x,y,z)];g=std::max(g,v);}
 }
#pragma omp parallel for
 for(int z=0;z<N;z++)for(int y=0;y<NY;y++)for(int x=0;x<N;x++){size_t i=ix(x,y,z);if(sdf[i]<-.35f)continue;V p{x*DX-edge,y*DY+LOW,z*DX-edge};float e=sdf[i]+.82f*(noise(p*1.85f)-.5f)+.49f*(noise(p*4.1f)-.5f)+.22f*(noise(p*8.55f)-.5f)+.065f*(noise(p*16.f)-.5f);float base=smooth((p.y-.18f- .22f*noise(p*2.f))/.61f);dens[i]=clamp((e+.095f)*2.)*base*(.66f+.35f*noise(p*3.7f));}
 V sun=unit({-.55f,.87f,-.34f});
#pragma omp parallel for
 for(int z=0;z<N;z++)for(int y=0;y<NY;y++)for(int x=0;x<N;x++){size_t i=ix(x,y,z);if(dens[i]<.0001f)continue;V p{x*DX-edge,y*DY+LOW,z*DX-edge};float t=.12f,od=0;for(int k=0;k<21;k++){float ds=.16f+.014f*k;od+=sample(dens,p+sun*t)*ds;t+=ds;}li[i]=exp(-1.65f*od);}
 std::vector<uint8_t> out(W*H*3);
#pragma omp parallel for
 for(int y=0;y<H;y++)for(int x=0;x<W;x++){float alt=1.5707963f*(1.-(y+.5f)/H),az=6.2831853f*((x+.5f)/W-.5f);V d{cosf(az)*cosf(alt),sinf(alt),sinf(az)*cosf(alt)};float h=d.y;float skyT=exp(-h*5.6f);V sky={.001f+.29f*skyT,.021f+.455f*skyT,.35f+.47f*skyT};V light={0,0,0};float T=1;float tail=std::min(53.f,8.f/std::max(h,.001f));float step=.090f;float dest=.48f/std::max(h,.001f);if(h<.018f)dest=tail;
 for(float t=dest;t<tail&&T>.005f;t+=step){V p=d*t;auto rho=sample(dens,p);if(rho<.001f)continue;float direct=sample(li,p);float phase=.87f+.38f*std::pow(clamp(dot(d,sun)),4);float aerial=1-exp(-.012f*t);V radiance={.096f+.99f*direct*phase,.20f+.92f*direct*phase,.42f+.74f*direct*phase};radiance=radiance*(1-aerial)+V{.55f,.71f,.90f}*aerial;float edgeMod=.70f+.60f*noise(p*14.9f);float e=1-exp(-rho*step*2.45f*edgeMod);light=light+radiance*(T*e);T*=1-e;}
 V result=light+sky*T;int k=(y*W+x)*3;out[k]=(uint8_t)lround(255*pow(clamp(result.x),1/2.2f));out[k+1]=(uint8_t)lround(255*pow(clamp(result.y),1/2.2f));out[k+2]=(uint8_t)lround(255*pow(clamp(result.z),1/2.2f));}
 FILE*f=fopen(av[1],"wb");if(!f)return 2;auto n=fwrite(out.data(),1,out.size(),f);fclose(f);return n==out.size()?0:3;}
