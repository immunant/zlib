// Differential encoder lifecycle, allocator ordering and size bounds.
#include "trace.h"
#include <stdint.h>

static void bounds(z_stream *s) {
    static const size_t lengths[] = {
        0, 1, 8, 31, 127, 128, 255, 256, 511, 512, 2047, 2048, 4095, 4096,
        16383, 16384, 32768, 33554431, 33554432, UINT_MAX, (size_t)UINT_MAX+1,
        SIZE_MAX/2, SIZE_MAX-(SIZE_MAX>>3), SIZE_MAX-(SIZE_MAX>>5),
        SIZE_MAX-(SIZE_MAX>>12), SIZE_MAX-17, SIZE_MAX-1, SIZE_MAX
    };
    for (unsigned i=0; i<sizeof(lengths)/sizeof(*lengths); ++i) {
        size_t n=lengths[i];
        printf("bound %zu %zu %lu %zu %lu\n", n, deflateBound_z(s,n),
               deflateBound(s,n), compressBound_z(n), compressBound(n));
    }
}

static void test(int level, int method, int bits, int mem, int strategy, unsigned fail) {
    z_stream s = {0};
    struct counts c = {.stream=&s, .fail=fail};
    s.zalloc=allocate;
    s.zfree=release;
    s.opaque=&c;
    s.next_in=input;
    s.next_out=output;
    s.total_in=17;
    s.total_out=42;
    s.avail_in=s.avail_out=5;
    s.msg="before";
    s.adler=123;
    s.reserved=91;
    printf("test %d %d %d %d %d %u\n",level,method,bits,mem,strategy,fail);
    int rc=deflateInit2(&s,level,method,bits,mem,strategy);
    trace("init",rc,&s);
    if (rc==Z_OK) {
        assert(!fail && c.attempts==5);
        unsigned pending=UINT_MAX;
        int valid=-1, used=-1;
        CALL(deflatePending(&s,&pending,&valid));
        CALL(deflateUsed(&s,&used));
        printf("pending %u %d %d\n",pending,valid,used);
        CALL(deflatePending(&s,NULL,NULL));
        CALL(deflateUsed(&s,NULL));
        bounds(&s);
        gz_header h={0};
        h.name=(Bytef *)"sample";
        h.comment=(Bytef *)"";
        h.extra=input;
        h.extra_len=sizeof(input);
        h.hcrc=1;
        CALL(deflateSetHeader(&s,&h));
        if (bits>15) bounds(&s);
        CALL(deflateTune(&s,3,5,22,12));
        s.total_in=999;
        s.total_out=888;
        s.msg="discard";
        s.adler=7;
        CALL(deflateResetKeep(&s));
        if (bits>15) {
            h.name=NULL;
            h.extra=NULL;
            h.hcrc=0;
            bounds(&s);
        }
        CALL(deflateReset(&s));
        CALL(deflateSetHeader(&s,NULL));
        CALL(deflateEnd(&s));
    }
    assert(!s.state);
    for (unsigned i=0;i<8;i++) assert(!c.live[i]);
}

int main(void) {
    VERIFY_LOADED(deflateInit_);
    VERIFY_LOADED(deflateInit2_);
    VERIFY_LOADED(deflateReset);
    VERIFY_LOADED(deflateResetKeep);
    VERIFY_LOADED(deflateEnd);
    VERIFY_LOADED(deflateSetHeader);
    VERIFY_LOADED(deflatePending);
    VERIFY_LOADED(deflateUsed);
    VERIFY_LOADED(deflateTune);
    VERIFY_LOADED(deflateBound);
    VERIFY_LOADED(deflateBound_z);
    VERIFY_LOADED(compressBound);
    VERIFY_LOADED(compressBound_z);
    z_stream s={0};
    bounds(NULL);
    bounds(&s);
    CALL(deflateInit_(&s,6,NULL,sizeof(s)));
    CALL(deflateInit_(&s,6,"0",sizeof(s)));
    CALL(deflateInit_(&s,6,ZLIB_VERSION,0));
    assert(deflateInit(NULL,6)==Z_STREAM_ERROR);
    CALL(deflateInit(&s,-1));
    bounds(&s);
    z_stream alias=s;
    trace("wrong owner",deflateReset(&alias),&alias);
    CALL(deflateEnd(&s));
    CALL(deflateEnd(&s));
    CALL(deflateReset(&s));
    CALL(deflateResetKeep(&s));
    CALL(deflateTune(&s,0,0,0,0));
    CALL(deflateSetHeader(&s,NULL));
    CALL(deflatePending(&s,NULL,NULL));
    CALL(deflateUsed(&s,NULL));
    for (unsigned fail=1;fail<=5;fail++) {
        test(6,8,15,8,0,fail);
        test(0,8,-9,1,4,fail);
        test(1,8,31,9,2,fail);
    }
    for (int bits=-17;bits<=33;bits++)
        for (int mem=1;mem<=9;mem++)
            test(mem,8,bits,mem,mem%5,0);
    for (int level=-2;level<=10;level++)
        for (int strategy=-1;strategy<=5;strategy++)
            test(level,8,15,8,strategy,0);
    test(0,8,15,9,0,0);
    test(6,7,15,8,0,0);
    test(1,8,INT_MIN,8,0,0);
    test(1,8,INT_MAX,8,0,0);
    test(1,8,15,0,0,0);
    test(1,8,15,10,0,0);
}
