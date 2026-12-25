// Finite point/strip light visibility queries; shares the static triangle accelerator with the sky baker.
#define main aero_sky_program
#include "sky_visibility.cpp"
#undef main
int main(int ac,char**av){if(ac!=3)return 2;FILE*f=fopen(av[1],"rb");if(!f)return 3;int32_t n[2];if(fread(n,4,2,f)!=2 || n[0]<1 || n[0]>4000000 || n[1]<1 || n[1]>500000)return 4;float guard=.01f;if(fread(&guard,4,1,f)!=1||guard<=0||guard>1.5f)return 4;Scene sc;sc.tri.resize(n[0]);for(auto&t:sc.tri){V v[3];if(fread(v,sizeof(V),3,f)!=3)return 5;t.a=v[0];t.e=v[1]-v[0];t.f=v[2]-v[0];t.c=(v[0]+v[1]+v[2])*(1.f/3.f);for(auto p:v)t.box.add(p);}sc.ids.resize(n[0]);std::iota(sc.ids.begin(),sc.ids.end(),0);sc.build(0,n[0]);std::vector<V> lines(size_t(n[1])*2);if(fread(lines.data(),sizeof(V),lines.size(),f)!=lines.size())return 6;fclose(f);std::vector<uint8_t> vis(n[1]);
#pragma omp parallel for schedule(dynamic,256)
for(int i=0;i<n[1];i++){V a=lines[2*i],v=lines[2*i+1]-a;float len=sqrt(dot(v,v));if(len<.03){vis[i]=255;continue;}V d=v*(1.f/len);float bias=std::min(guard,len*.28f);float far=len-bias-.007f;float hit=sc.hit(a+d*bias,d,far);vis[i]=hit>=far-.0002f?255:0;}FILE*g=fopen(av[2],"wb");if(!g)return 7;bool ok=fwrite(vis.data(),1,vis.size(),g)==vis.size();fclose(g);return ok?0:8;}
