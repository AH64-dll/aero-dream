/* Offline Linux diagnostic only. Exactly two fixed ffmpeg encoding paths and one fixed mux.
   No user-supplied switches, shell command strings, exported GL handles or shared app executor. */
#define _GNU_SOURCE
#include <spawn.h>
#include <unistd.h>
#include <fcntl.h>
#include <stdlib.h>
#include <stdint.h>
#include <errno.h>
#include <signal.h>
#include <pthread.h>
#include <sys/wait.h>
#include <time.h>
extern char **environ;
struct encoder {pid_t pid; int fd;};
static int wait_child(pid_t p){int s;while(waitpid(p,&s,0)<0){if(errno!=EINTR)return -1;}return WIFEXITED(s)?WEXITSTATUS(s):-1;}
static int safe_fd(int *f){if(*f>=3)return 0;int d=fcntl(*f,F_DUPFD_CLOEXEC,3);if(d<0)return -1;close(*f);*f=d;return 0;}
void *aero_video_open(uint32_t kind,const char *dest){
 if(kind>1||!dest||dest[0]!='/')return NULL;
 char *route[]={"ffmpeg","-hide_banner","-loglevel","error","-y","-f","image2pipe","-vcodec","ppm","-framerate","15","-i","pipe:0","-an","-vcodec","libx264","-threads","2","-preset","fast","-crf","18","-pix_fmt","yuv420p","-movflags","+faststart",(char*)dest,NULL};
 char *sensory[]={"ffmpeg","-v","error","-nostdin","-f","rawvideo","-pixel_format","rgb24","-video_size","960x540","-framerate","30","-i","pipe:0","-an","-c:v","libx264","-preset","fast","-threads","2","-crf","15","-pix_fmt","yuv420p","-movflags","+faststart",(char*)dest,NULL};
 int f[2];struct encoder *e=calloc(1,sizeof *e);if(!e)return NULL;if(pipe2(f,O_CLOEXEC)<0){free(e);return NULL;}
 if(safe_fd(&f[0])||safe_fd(&f[1]))goto fail;
 posix_spawn_file_actions_t a;if(posix_spawn_file_actions_init(&a))goto fail;
 int rc=posix_spawn_file_actions_adddup2(&a,f[0],STDIN_FILENO);
 if(!rc)rc=posix_spawn_file_actions_addclose(&a,f[0]);if(!rc)rc=posix_spawn_file_actions_addclose(&a,f[1]);
 if(!rc)rc=posix_spawnp(&e->pid,"ffmpeg",&a,NULL,kind==0?route:sensory,environ);
 posix_spawn_file_actions_destroy(&a);if(rc)goto fail;close(f[0]);e->fd=f[1];return e;
 fail: close(f[0]);close(f[1]);free(e);return NULL;
}
int aero_video_bytes(void *h,const uint8_t *p,size_t n){
 struct encoder *e=h;if(!e||!p||n>32*1024*1024)return -1;
 sigset_t only,old,pending;sigemptyset(&only);sigaddset(&only,SIGPIPE);
 if(pthread_sigmask(SIG_BLOCK,&only,&old))return -1;
 if(sigpending(&pending)<0){pthread_sigmask(SIG_SETMASK,&old,NULL);return -1;}
 int rc=0;while(n){ssize_t k=write(e->fd,p,n);if(k>0){p+=k;n-=(size_t)k;continue;}
   if(k<0&&errno==EINTR)continue;
   if(k<0&&errno==EPIPE&&!sigismember(&pending,SIGPIPE)){struct timespec t={0,0};while(sigtimedwait(&only,NULL,&t)<0&&errno==EINTR){}}
   rc=-1;break;}
 if(pthread_sigmask(SIG_SETMASK,&old,NULL))rc=-1;return rc;
}
int aero_video_close(void *h){struct encoder *e=h;if(!e)return -1;int fd_error=close(e->fd);int rc=wait_child(e->pid);free(e);return fd_error<0?-1:rc;}
int aero_video_mux(const char *pic,const char *wav,const char *dest){
 if(!pic||!wav||!dest||*pic!='/'||*wav!='/'||*dest!='/')return -1;
 char *argv[]={"ffmpeg","-hide_banner","-loglevel","error","-y","-i",(char*)pic,"-i",(char*)wav,"-map","0:v","-map","1:a","-c:v","copy","-c:a","aac","-b:a","128k","-movflags","+faststart",(char*)dest,NULL};
 pid_t pid;if(posix_spawnp(&pid,"ffmpeg",NULL,NULL,argv,environ))return -1;return wait_child(pid);
}
