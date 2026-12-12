// Compare raw bit prefixes and algorithm changes, including failed flushes.
#include "trace.h"

static Bytef data[196608], dest[262144];
static void record(z_stream *s, const char *call, int rc) {
    unsigned pending;
    int bits, used;
    trace(call,rc,s);
    assert(deflatePending(s,&pending,&bits)==Z_OK);
    assert(deflateUsed(s,&used)==Z_OK);
    printf("pending=%u bits=%d used=%d in=%td out=%td\n",pending,bits,used,
           s->next_in-data,s->next_out-dest);
    assert(fwrite(dest,1,s->next_out-dest,stdout)==(size_t)(s->next_out-dest));
    putchar('\n');
    s->next_out=dest;
    s->avail_out=sizeof(dest);
}

static void run(int width,int mem,int prefix,unsigned chunk) {
    z_stream s={0};
    struct counts c={.stream=&s};
    s.zalloc=allocate;
    s.zfree=release;
    s.opaque=&c;
    s.next_in=data;
    s.next_out=dest;
    s.avail_out=sizeof(dest);
    printf("case %d %d %d %u\n",width,mem,prefix,chunk);
    CALL(deflateInit2(&s,6,8,-width,mem,0));
    assert(s.state);
    for (int n=-1;n<=17;n++) {
        int rc=deflatePrime(&s,n,-0x1357);
        record(&s,"prime",rc);
    }
    record(&s,"prefix",deflatePrime(&s,prefix,0x4567));
    CALL(deflateParams(&s,-2,0));
    CALL(deflateParams(&s,10,0));
    CALL(deflateParams(&s,1,-1));
    CALL(deflateParams(&s,1,5));
    CALL(deflateParams(&s,1,0));
    const int levels[]={2,3,6,9,0,1,0,6,4,0,9,-1,1,6,0,6};
    const int strategies[]={0,0,0,0,0,0,0,1,2,0,3,4,0,0,0,0};
    for (unsigned i=0;i<sizeof(levels)/sizeof(*levels);i++) {
        s.next_in=data+i;
        s.avail_in=chunk;
        s.avail_out=(i%3==0 ? 7 : sizeof(dest));
        record(&s,"encode",deflate(&s,Z_NO_FLUSH));
        s.avail_out=i%5;
        int rc=deflateParams(&s,levels[i],strategies[i]);
        record(&s,"change",rc);
        while (rc==Z_BUF_ERROR) {
            rc=deflateParams(&s,levels[i],strategies[i]);
            record(&s,"retry",rc);
        }
        assert(rc==Z_OK);
        if (s.avail_in)
            record(&s,"rest",deflate(&s,Z_NO_FLUSH));
        assert(!s.avail_in);
    }
    record(&s,"finish",deflate(&s,Z_FINISH));
    CALL(deflateParams(&s,0,0));
    CALL(deflateEnd(&s));
    for (unsigned i=0;i<12;i++) assert(!c.live[i]);
}

int main(void) {
    VERIFY_LOADED(deflatePrime);
    VERIFY_LOADED(deflateParams);
    VERIFY_LOADED(deflate);
    assert(deflatePrime(NULL,1,1)==Z_STREAM_ERROR);
    assert(deflateParams(NULL,1,1)==Z_STREAM_ERROR);
    const char *value_seed = getenv("ZLIB_TEST_SEED");
    unsigned r = value_seed ? strtoul(value_seed, NULL, 10) : 1;
    for (unsigned i=0;i<sizeof(data);i++) {
        r=r*1664525U+1013904223U;
        data[i]=i%407<152 ? r>>24 : i%53;
    }
    for (int i=0;i<=16;i++) {
        run(9+i%7,1+i%9,i,(unsigned[]){1,3,257,262,1024,16384,65537}[i%7]);
    }
    run(15,8,7,131072);
    // No longer match is possible after a full 258-byte match, even
    // when the tuning threshold is larger than the format maximum.
    z_stream s={0};
    VERIFY_LOADED(deflateTune);
    memset(data,'x',4096);
    CALL(deflateInit(&s,6));
    CALL(deflateTune(&s,8,16,300,128));
    s.next_in=data;
    s.avail_in=4096;
    s.next_out=dest;
    s.avail_out=sizeof(dest);
    record(&s,"tuned",deflate(&s,Z_FINISH));
    CALL(deflateEnd(&s));
}
