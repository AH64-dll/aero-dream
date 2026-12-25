/* A04 original isolated-interruption case only: same binary, fixed verb, no shell.
 * Rattle callers own the two NUL-terminated buffers until return.
 * The child's status (77 = interrupted), signal, spawn or wait error are distinct
 * from a successful publication. No dependency of any shipping target. */
#include <spawn.h>
#include <errno.h>
#include <sys/wait.h>
#include <string.h>
extern char **environ;
int aero_interrupt_wait(const char *phase,const char *dir){
 static const char *allowed[]={"created","partial","written","synced","verified","published","cleaned","complete"};
 if(!phase||!dir||dir[0]!='/')return -1;
 int ok=0;for(unsigned i=0;i<sizeof allowed/sizeof allowed[0];i++) if(!strcmp(phase,allowed[i]))ok=1;
 if(!ok)return -1;
 char *const av[]={"aero-existing-storage-cases","interrupted_publication",(char *)phase,(char *)dir,0};
 pid_t p;int rc=posix_spawn(&p,"/proc/self/exe",0,0,av,environ);if(rc)return -1;
 int status;while(waitpid(p,&status,0)==-1)if(errno!=EINTR)return -1;
 return WIFEXITED(status)?WEXITSTATUS(status):-2;
}
