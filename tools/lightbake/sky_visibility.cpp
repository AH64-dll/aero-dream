// Original, portable CPU bake helper, C++17. Does not link the game, external assets or graphics.
// World-space triangle hierarchy with closest-hit smooth finite-distance occlusion. Scene read-only.
#include <vector>
#include <array>
#include <numeric>
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdint>
#include <cstring>
struct V{float x,y,z; float at(int i)const{return i==0?x:i==1?y:z;}V operator+(V b)const{return{x+b.x,y+b.y,z+b.z};}V operator-(V b)const{return{x-b.x,y-b.y,z-b.z};}V operator*(float k)const{return{x*k,y*k,z*k};}};
float dot(V a,V b){return a.x*b.x+a.y*b.y+a.z*b.z;}V cross(V a,V b){return{a.y*b.z-a.z*b.y,a.z*b.x-a.x*b.z,a.x*b.y-a.y*b.x};}V unit(V a){return a*(1.f/std::sqrt(std::max(dot(a,a),1e-14f)));}
struct Box{V a={1e20f,1e20f,1e20f},b={-1e20f,-1e20f,-1e20f};void add(V w){a={std::min(a.x,w.x),std::min(a.y,w.y),std::min(a.z,w.z)};b={std::max(b.x,w.x),std::max(b.y,w.y),std::max(b.z,w.z)};}};
struct Tri{V a,e,f,c;Box box;};struct Tree{Box box;int first=0,last=0,left=-1,right=-1;};
struct Scene{std::vector<Tri> tri;std::vector<int> ids;std::vector<Tree> tree;
int build(int lo,int hi){int q=tree.size();tree.emplace_back();Box b,c;
for(int i=lo;i<hi;++i){auto &t=tri[ids[i]];b.add(t.box.a);b.add(t.box.b);c.add(t.c);}tree[q].box=b;tree[q].first=lo;tree[q].last=hi;
if(hi-lo>8){V e=c.b-c.a;int k=e.x>e.y?(e.x>e.z?0:2):(e.y>e.z?1:2),mi=(lo+hi)/2;
std::nth_element(ids.begin()+lo,ids.begin()+mi,ids.begin()+hi,[&](int a,int b){return tri[a].c.at(k)<tri[b].c.at(k);});
int l=build(lo,mi),r=build(mi,hi);tree[q].left=l;tree[q].right=r;}return q;}
bool box(const Box &b,V o,V inv,float far)const{float lo=0,hi=far;for(int k=0;k<3;k++){float a=(b.a.at(k)-o.at(k))*inv.at(k),z=(b.b.at(k)-o.at(k))*inv.at(k);lo=std::max(lo,std::min(a,z));hi=std::min(hi,std::max(a,z));if(hi<lo)return false;}return true;}
float hit(V o,V d,float far)const{V inv={1.f/(std::abs(d.x)<1e-9f?1e-9f:d.x),1.f/(std::abs(d.y)<1e-9f?1e-9f:d.y),1.f/(std::abs(d.z)<1e-9f?1e-9f:d.z)};int stack[96],n=1;stack[0]=0;float best=far;
while(n){auto &t=tree[stack[--n]];if(!box(t.box,o,inv,best))continue;if(t.left>=0){stack[n++]=t.left;stack[n++]=t.right;continue;}for(int j=t.first;j<t.last;j++){auto &v=tri[ids[j]];V h=cross(d,v.f);float det=dot(v.e,h);if(std::abs(det)<1e-10f)continue;float id=1.f/det;V s=o-v.a;float u=id*dot(s,h);if(u<0||u>1)continue;V q=cross(s,v.e);float k=id*dot(d,q);if(k<0||u+k>1)continue;float a=id*dot(v.f,q);if(a>.0006f && a<best)best=a;}}
return best;}
};
int main(int ac,char **av){if(ac!=3)return 2;FILE*f=fopen(av[1],"rb");if(!f)return 3;int32_t in[3];if(fread(in,4,3,f)!=3 || in[0]<=0 || in[0]>4000000 || in[1]<1 || in[1]>100000 || in[2]<8 || in[2]>192)return 4;
Scene sc;sc.tri.resize(in[0]);for(auto &t:sc.tri){V p[3];if(fread(p,sizeof(V),3,f)!=3)return 5;t.a=p[0];t.e=p[1]-p[0];t.f=p[2]-p[0];t.c=(p[0]+p[1]+p[2])*(1.f/3.f);for(auto x:p)t.box.add(x);}sc.ids.resize(in[0]);std::iota(sc.ids.begin(),sc.ids.end(),0);sc.build(0,in[0]);std::vector<float> data(size_t(in[1])*8);if(fread(data.data(),sizeof(float),data.size(),f)!=data.size())return 6;fclose(f);std::vector<uint8_t> output(in[1]);
#pragma omp parallel for schedule(dynamic,128)
for(int i=0;i<in[1];i++){float*v=data.data()+i*8;V p{v[0],v[1],v[2]},N=unit({v[3],v[4],v[5]});V T=unit(cross(std::abs(N.y)<.93f?V{0,1,0}:V{0,0,1},N)),B=cross(N,T);float radius=v[6],bias=v[7];p=p+N*bias;float sum=0;
for(int k=0;k<in[2];k++){float z=(k+.5f)/in[2],rr=sqrt(z),phi=k*2.39996323f;V dir=T*(cos(phi)*rr)+B*(sin(phi)*rr)+N*sqrt(1.f-z);
float h=sc.hit(p,dir,radius);float rel=std::clamp(h/radius,0.f,1.f);float trans=rel*rel*(3.f-2.f*rel);sum+=.055f+.945f*trans;}
output[i]=std::lround(std::clamp(sum/in[2],0.f,1.f)*255.f);}
FILE *g=fopen(av[2],"wb");if(!g)return 7;int ok=fwrite(output.data(),1,output.size(),g)==output.size();fclose(g);return ok?0:8;}
