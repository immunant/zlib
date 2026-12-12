// Exercise the public gzgetc macro as well as the exported functions.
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

static Bytef raw[65537], encoded[140000], out[131072];
static const char path[]="input.gz";

static void trace(gzFile f,const char *op,long long result) {
    int err;
    const char *msg=gzerror(f,&err);
    printf("%s %lld pos=%lld offset=%lld eof=%d have=%u err=%d msg=%s\n",
           op,result,(long long)gztell64(f),(long long)gzoffset64(f),
           gzeof(f),f->have,err,msg);
    assert(gztell(f)==gztell64(f) && gzoffset(f)==gzoffset64(f));
}
#define CALL(expr) trace(f,#expr,(expr))

static int get(gzFile f,unsigned n) {
    assert(n<=sizeof(out));
    memset(out,0xa5,n);
    int got=gzread(f,out,n);
    trace(f,"read",got);
    assert(got<=(int)n);
    if(got>0) assert(fwrite(out,1,got,stdout)==(size_t)got);
    for (unsigned i=got<0?0:(unsigned)got;i<n;i++) assert(out[i]==0xa5);
    return got;
}

static void run(const Bytef *src,size_t len,unsigned size,const char *mode) {
    printf("case %zu %u %s\n",len,size,mode);
    int fd=open(path,O_WRONLY|O_CREAT|O_TRUNC,0600);
    assert(fd>=0 && write(fd,src,len)==(ssize_t)len && !close(fd));
    gzFile f=gzopen(path,mode);
    assert(f);
    CALL(gzbuffer(f,size));
    CALL(gzdirect(f));
    CALL(gzbuffer(f,128));
    CALL(gzungetc(0x141,f));
    CALL(gzungetc(-1,f));
    CALL(gzgetc(f));
    CALL((gzgetc)(f));
    CALL(gzgetc_(f));
    for (int i=0;i<5;i++) {
        memset(out,0xa5,256);
        CALL(gzgets(f,(char *)out,(int[]){0,1,8,13,256}[i])!=NULL);
        assert(fwrite(out,1,256,stdout)==256);
    }
    CALL(gzseek(f,7,SEEK_CUR));
    get(f,21);
    CALL(gzseek64(f,3,SEEK_SET));
    memset(out,0xa5,99);
    CALL(gzfread(out,9,11,f));
    assert(fwrite(out,1,99,stdout)==99);
    CALL(gzrewind(f));
    get(f,0);
    get(f,1);
    get(f,65536);
    get(f,131072);
    get(f,8);
    CALL(gzungetc('!',f));
    get(f,7);
    gzclearerr(f);
    CALL(gzseek(f,123456,SEEK_SET));
    get(f,4);
    CALL(gzrewind(f));
    CALL(gzfread(NULL,SIZE_MAX,2,f));
    gzclearerr(f);
    CALL(gzread(f,NULL,UINT_MAX));
    gzclearerr(f);
    CALL(gzrewind(f));
    get(f,131072);
    printf("close %d\n",gzclose_r(f));
}

static size_t member(Bytef *dst, unsigned n) {
    z_stream s={0};
    assert(deflateInit2(&s,6,8,31,8,0)==Z_OK);
    s.next_in=raw;
    s.avail_in=n;
    s.next_out=dst;
    s.avail_out=66000;
    assert(deflate(&s,Z_FINISH)==Z_STREAM_END);
    assert(deflateEnd(&s)==Z_OK);
    return s.total_out;
}

static void pipe_input(size_t n) {
    int p[2];
    assert(pipe2(p,O_NONBLOCK)==0);
    gzFile f=gzdopen(p[0],"rN");
    assert(f);
    CALL(gzbuffer(f,32));
    get(f,20);
    assert(write(p[1],encoded,3)==3);
    CALL(gzdirect(f));
    get(f,64);
    assert(write(p[1],encoded+3,n-3)==(ssize_t)n-3);
    get(f,512);
    get(f,64);
    assert(!close(p[1]));
    get(f,64);
    printf("close %d\n",gzclose(f));
}

int main(void) {
    VERIFY_LOADED(gzread);
    VERIFY_LOADED(gzfread);
    VERIFY_LOADED(gzgets);
    VERIFY_LOADED(gzgetc);
    VERIFY_LOADED(gzgetc_);
    VERIFY_LOADED(gzungetc);
    VERIFY_LOADED(gzdirect);
    char tmp[]="/tmp/zlib-read-XXXXXX";
    assert(mkdtemp(tmp) && !chdir(tmp));
    for (unsigned i=0;i<sizeof(raw);i++) raw[i]=i%37 ? 'a'+i%26 : '\n';
    size_t n=member(encoded,333);
    pipe_input(n);
    size_t all=n+member(encoded+n,sizeof(raw));
    size_t empty=member(encoded+all,0);
    for (unsigned i=0;i<4;i++) {
        unsigned size=(unsigned[]){8,31,8192,32768}[i];
        run(raw,sizeof(raw),size,"r");
        run(raw,3,size,"rG");
        run(raw,0,size,"r");
        run(encoded,3,size,"r");
        run(encoded,7,size,"rG");
        run(encoded,n-2,size,"r");
        run(encoded,all,size,"r");
        run(encoded,all+empty,size,"r");
        run(encoded+all,empty,size,"r");
        encoded[n-8]^=1;
        run(encoded,n,size,"r");
        encoded[n-8]^=1;
        encoded[12]^=0x55;
        run(encoded,n,size,"rG");
        encoded[12]^=0x55;
    }
    memcpy(encoded+n,"trailing junk",13);
    run(encoded,n+13,8,"r");
    gzFile f=gzopen(path,"r");
    assert(f);
    CALL(gzbuffer(f,8));
    for (int i=0;i<17;i++) CALL(gzungetc(i,f));
    printf("close %d\n",gzclose(f));
    assert(!unlink(path) && !chdir("/") && !rmdir(tmp));
}
