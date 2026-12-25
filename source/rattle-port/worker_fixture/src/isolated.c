/* Private first-party fixture, single threaded. No library path or symbol supplied by the client.
   A dlopen object must outlive its two function addresses. It is retained until worker exit. */
#include <dlfcn.h>
#include <stdint.h>
#include <stddef.h>
#include <unistd.h>
#include <string.h>
#include <limits.h>
struct row {uint32_t mask,tick,close,hp,damage;};
_Static_assert(sizeof(struct row)==20 && _Alignof(struct row)==4,"fixture ABI");
int32_t aero_fixture_fixed_batch(uint32_t rev,const struct row *in,uint32_t *out,size_t n){
 typedef int32_t (*batch_fn)(uint32_t,const struct row*,uint32_t*,size_t);
 typedef uint64_t (*info_fn)(void);
 static batch_fn batch;static int attempted;
 if(!attempted){attempted=1;char path[PATH_MAX];ssize_t len=readlink("/proc/self/exe",path,sizeof path);if(len<0||(size_t)len>=sizeof path)return -1;path[len]=0;
   char *end=strrchr(path,'/');const char name[]="libaero_rules.so";if(!end||(size_t)(end+1-path)>sizeof(path)-sizeof(name))return -1;
   memcpy(end+1,name,sizeof name);void *h=dlopen(path,RTLD_NOW|RTLD_LOCAL);if(!h)return -1;
   info_fn desc=(info_fn)dlsym(h,"aero_k3_descriptor_v1");batch_fn call=(batch_fn)dlsym(h,"aero_k3_batch_v1");
   if(!desc||!call||desc()!=UINT64_C(0x0001000100140001)){dlclose(h);return -1;}batch=call;
 }
 return batch?batch(rev,in,out,n):-1;
}
