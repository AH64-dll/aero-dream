/* Offline gate only. Argv elements are never joined or interpreted by a shell. */
#include <spawn.h>
#include <stdlib.h>
#include <errno.h>
#include <sys/wait.h>
#include <stdint.h>
extern char **environ;
int aero_gate_wait(const char *script, size_t n, const char *const *args) {
    if (!script || !*script || (n && !args) || n>SIZE_MAX/sizeof(char*)-3) return -1;
    char **v=calloc(n+3,sizeof(*v)); if (!v) return -1;
    v[0]="python3";v[1]=(char*)script;
    for (size_t i=0;i<n;i++) {if (!args[i]) {free(v);return -1;} v[i+2]=(char*)args[i];}
    pid_t pid;int rc=posix_spawnp(&pid,"python3",NULL,NULL,v,environ);free(v);
    if(rc)return -1;
    int status;while(waitpid(pid,&status,0)<0){if(errno!=EINTR)return -1;}
    return WIFEXITED(status)?WEXITSTATUS(status):2;
}
