// Verify file ownership, offsets, error strings and physical output bytes.
#define _GNU_SOURCE
#define _LARGEFILE64_SOURCE 1
#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdint.h>
#include <string.h>
#include <unistd.h>
#include <zlib.h>
#define EXPECT_ZLIB getenv("TEST_LIBRARY")
#include "verify-loaded.h"

static unsigned char data[98304];

static void trace(gzFile f, const char *op, long long result) {
    int err=99;
    const char *msg=gzerror(f,&err);
    printf("%s %lld pos=%lld offset=%lld eof=%d err=%d msg=%s\n",
           op,result,(long long)gztell64(f),(long long)gzoffset64(f),
           gzeof(f),err,msg);
    assert(gztell(f)==gztell64(f));
    assert(gzoffset(f)==gzoffset64(f));
}
#define CALL(expr) trace(f,#expr,(expr))

static void contents(const char *path) {
    int fd=open(path,O_RDONLY);
    assert(fd>=0);
    unsigned char buf[8192];
    ssize_t n;
    while ((n=read(fd,buf,sizeof(buf)))>0)
        assert(fwrite(buf,1,n,stdout)==(size_t)n);
    assert(n==0 && close(fd)==0);
    putchar('\n');
}

static void run(const char *path,const char *mode,unsigned size) {
    printf("case %s %u\n",mode,size);
    gzFile f=gzopen64(path,mode);
    assert(f);
    CALL(gzclose_r(f));
    CALL(gzrewind(f));
    CALL(gzbuffer(f,UINT_MAX));
    CALL(gzbuffer(f,size));
    CALL(gzsetparams(f,1,0));
    CALL(gzseek(f,19,SEEK_SET));
    CALL(gzseek64(f,1,SEEK_CUR));
    CALL(gzseek(f,-1,SEEK_CUR));
    CALL(gzseek(f,0,SEEK_END));
    CALL(gzwrite(f,"a",1));
    CALL(gzputc(f,511));
    CALL(gzputs(f,"gzip test"));
    CALL(gzbuffer(f,1024));
    CALL(gzflush(f,-1));
    CALL(gzwrite(f,NULL,0));
    CALL(gzfwrite(NULL,0,SIZE_MAX,f));
    CALL(gzwrite(f,data,15));
    CALL(gzfwrite(data+15,7,13,f));
    CALL(gzflush(f,Z_PARTIAL_FLUSH));
    CALL(gzwrite(f,data,111));
    CALL(gzsetparams(f,9,Z_FILTERED));
    CALL(gzwrite(f,data,sizeof(data)));
    CALL(gzflush(f,Z_FULL_FLUSH));
    CALL(gzflush(f,Z_FINISH));
    CALL(gzwrite(f,data,257));
    CALL(gzseek64(f,3000,SEEK_CUR));
    CALL(gzflush(f,Z_SYNC_FLUSH));
    CALL(gzwrite(f,NULL,UINT_MAX));
    CALL(gzputs(f,"bad"));
    gzclearerr(f);
    CALL(gzfwrite(NULL,SIZE_MAX,2,f));
    gzclearerr(f);
    CALL(gzseek(f,10,SEEK_CUR));
    printf("close %d\n",gzclose_w(f));
    contents(path);
}

static void stalled(void) {
    int p[2];
    assert(pipe2(p,O_NONBLOCK)==0);
    unsigned char buf[4096]={0};
    while (write(p[1],buf,sizeof(buf))>0) {}
    assert(errno==EAGAIN);
    gzFile f=gzdopen(p[1],"wTN");
    assert(f);
    CALL(gzbuffer(f,32));
    CALL(gzputs(f,"retry"));
    CALL(gzflush(f,Z_SYNC_FLUSH));
    while (read(p[0],buf,sizeof(buf))>0) {}
    assert(errno==EAGAIN);
    CALL(gzflush(f,Z_SYNC_FLUSH));
    assert(read(p[0],buf,sizeof(buf))==5 && !memcmp(buf,"retry",5));
    assert(gzclose(f)==Z_OK && close(p[0])==0);
}

// gz_comp can leave direct input pending across a nonblocking stall.
// Keep the C input alive through flush and check every retried byte.
static void stalled_direct(unsigned len) {
    int p[2];
    assert(!pipe2(p,O_NONBLOCK));
    unsigned char buf[4096]={0}, src[4096];
    assert(len<=sizeof(src));
    for (unsigned i=0;i<len;i++) src[i]=(unsigned char)(i*17);
    while (write(p[1],buf,sizeof(buf))>0) {}
    assert(errno==EAGAIN);
    gzFile f=gzdopen(p[1],"wTN");
    assert(f);
    CALL(gzbuffer(f,32));
    CALL(gzwrite(f,src,len));
    CALL(gzflush(f,Z_SYNC_FLUSH));
    while (read(p[0],buf,sizeof(buf))>0) {}
    assert(errno==EAGAIN);
    CALL(gzflush(f,Z_SYNC_FLUSH));
    assert(read(p[0],buf,sizeof(buf))==(ssize_t)len);
    assert(!memcmp(src,buf,len));
    assert(!gzclose(f) && !close(p[0]));
}

int main(void) {
    VERIFY_LOADED(gzopen);
    VERIFY_LOADED(gzopen64);
    VERIFY_LOADED(gzdopen);
    VERIFY_LOADED(gzwrite);
    VERIFY_LOADED(gzclose);
    assert(!gzopen(NULL,"w") && !gzopen("a",NULL) && !gzdopen(-1,"r"));
    assert(!gzopen("a","w+") && !gzopen("a","Gwb") && !gzopen("a","rT") && !gzopen("a",""));
    assert(gzclose(NULL)==Z_STREAM_ERROR && gzbuffer(NULL,10)==-1);
    assert(!gzerror(NULL,NULL) && gzeof(NULL)==0);
    assert(gzseek(NULL,1,0)==-1 && gzrewind(NULL)==-1);
    assert(gztell(NULL)==-1 && gzoffset(NULL)==-1);
    gzclearerr(NULL);
    stalled();
    stalled_direct(32);
    stalled_direct(4096);
    char tmp[]="/tmp/zlib-write-XXXXXX";
    assert(mkdtemp(tmp) && chdir(tmp)==0);
    const char *path="test.gz";
    int fd=open(path,O_RDWR|O_CREAT|O_EXCL,0600);
    assert(fd>=0 && !gzopen(path,"wx"));
    gzFile f=gzdopen(fd,"weN");
    assert(f);
    printf("flags %d %d\n",fcntl(fd,F_GETFD),fcntl(fd,F_GETFL));
    CALL(gzclose_r(f));
    CALL(gzwrite(f,"b",1));
    CALL(gzseek(f,18,SEEK_SET));
    assert(gzclose(f)==Z_OK && fcntl(fd,F_GETFD)<0 && errno==EBADF);
    contents(path);
    unsigned seed=1;
    for (unsigned i=0;i<sizeof(data);i++) {
        seed=seed*1664525U+1013904223U;
        data[i]=i%256<157 ? seed>>24 : i%17;
    }
    const char *modes[]={"wb","a9","w0","wT","wh","wR","wF","wf","wb"};
    for (unsigned i=0;i<9;i++)
        run(path,modes[i],(unsigned[]){0,8,17,33,127,257,8192,32768,131072}[i]);
    f=gzopen(path,"rb");
    assert(f);
    CALL(gzseek(f,13,SEEK_SET));
    CALL(gzseek(f,2,SEEK_SET));
    CALL(gzrewind(f));
    CALL(gzclose_w(f));
    CALL(gzwrite(f,data,11));
    assert(gzclose_r(f)==Z_OK);
    assert(!unlink(path) && chdir("/") == 0 && rmdir(tmp)==0);
    f=gzopen("/dev/full","wb");
    assert(f);
    CALL(gzwrite(f,data,sizeof(data)));
    CALL(gzflush(f,Z_FINISH));
    printf("full close %d\n",gzclose(f));
}
