// Compare dictionary bytes, public cursors and ownership on every copy path.
#include "trace.h"

static Bytef dict[70000];
static void history(z_stream *s) {
    Bytef result[32768];
    unsigned n=UINT_MAX, other=0;
    int rc=deflateGetDictionary(s,result,&n);
    trace("history",rc,s);
    assert(rc==Z_OK && n<=sizeof(result));
    assert(deflateGetDictionary(s,NULL,&other)==Z_OK && other==n);
    assert(deflateGetDictionary(s,result,NULL)==Z_OK);
    printf("length %u bound %lu\n",n,deflateBound(s,1234));
    assert(fwrite(result,1,n,stdout)==n);
    putchar('\n');
}

static void run(int bits, unsigned fail, int load) {
    z_stream s={0}, copy={0};
    struct counts c={.stream=&s, .fail=fail};
    s.opaque=&c;
    s.zalloc=allocate;
    s.zfree=release;
    s.next_in=input;
    s.avail_in=sizeof(input);
    s.next_out=output;
    s.avail_out=sizeof(output);
    printf("case %d %u %d\n",bits,fail,load);
    CALL(deflateInit2(&s,6,Z_DEFLATED,bits,8,0));
    assert(s.state);
    history(&s);
    CALL(deflateSetDictionary(&s,NULL,0));
    if (load) {
        unsigned lengths[]={0,1,1,2,3,257,253,262,500,1029,32767,32768,65537,91};
        for (unsigned i=0;i<sizeof(lengths)/sizeof(*lengths);i++) {
            CALL(deflateSetDictionary(&s,dict+i,lengths[i]));
            history(&s);
        }
        CALL(deflateResetKeep(&s));
        history(&s);
    }
    CALL(deflateCopy(NULL,&s));
    c.stream=&copy;
    int rc=deflateCopy(&copy,&s);
    trace("copy",rc,&copy);
    printf("same state %d\n",s.state==copy.state);
    assert(rc==(fail ? Z_MEM_ERROR : Z_OK));
    if (rc==Z_OK) {
        history(&copy);
        CALL(deflateSetDictionary(&s,dict,379));
        history(&s);
        history(&copy);
        CALL(deflateReset(&s));
        history(&s);
        history(&copy);
        trace("end copy",deflateEnd(&copy),&copy);
    }
    c.stream=&s;
    CALL(deflateEnd(&s));
    for (unsigned i=0;i<12;i++) assert(!c.live[i]);
}

int main(void) {
    VERIFY_LOADED(deflateSetDictionary);
    VERIFY_LOADED(deflateGetDictionary);
    VERIFY_LOADED(deflateCopy);
    assert(deflateCopy(NULL,NULL)==Z_STREAM_ERROR);
    assert(deflateSetDictionary(NULL,dict,1)==Z_STREAM_ERROR);
    assert(deflateGetDictionary(NULL,NULL,NULL)==Z_STREAM_ERROR);
    for (unsigned i=0;i<sizeof(dict);i++) dict[i]=(Bytef)(i*73+i/113);
    for (int width=9;width<=15;width++) {
        run(width,0,1);
        run(-width,0,1);
    }
    run(31,0,1);
    run(15,0,0);
    for (unsigned fail=6;fail<=10;fail++) {
        run(15,fail,1);
        run(-9,fail,0);
    }
}
