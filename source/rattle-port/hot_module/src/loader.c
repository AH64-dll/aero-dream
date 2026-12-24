/* Development-only loader for swappable rules. Modules are never unloaded: Rattle objects must stay mapped. */
#include <dlfcn.h>
#include <stdint.h>
#include <stddef.h>
typedef int64_t (*step_fn)(const uint8_t*,size_t,const int8_t*,uint8_t*,size_t);
enum {MAX=4096};
static step_fn steps[MAX];static int count;
/* Slot number, or: -1 load, -2 symbols, -3 ABI, -4 init, -5 full. */
int32_t aero_hot_open(const char *path,const uint8_t *t,size_t tn,const uint8_t *r,size_t rn){
 if(count==MAX)return -5;
 void *h=dlopen(path,RTLD_NOW|RTLD_LOCAL);if(!h)return -1;
 uint64_t (*abi)(void)=(uint64_t(*)(void))dlsym(h,"aero_hot_abi");
 int32_t (*init)(const uint8_t*,size_t,const uint8_t*,size_t)=(int32_t(*)(const uint8_t*,size_t,const uint8_t*,size_t))dlsym(h,"aero_hot_init");
 step_fn step=(step_fn)dlsym(h,"aero_hot_step");
 if(!abi||!init||!step)return -2;
 if(abi()!=1)return -3;
 if(init(t,tn,r,rn))return -4;
 steps[count]=step;return count++;
}
int64_t aero_hot_call(int32_t slot,const uint8_t *s,size_t n,const int8_t *i,uint8_t *o,size_t cap){
 return slot<0||slot>=count?-3:steps[slot](s,n,i,o,cap);
}
