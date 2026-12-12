// Compare one-shot compression including partial writes on Z_BUF_ERROR.
#define _GNU_SOURCE
#include <assert.h>
#include <limits.h>
#include <string.h>
#include <sys/mman.h>
#include <zlib.h>
#define EXPECT_ZLIB getenv("TEST_LIBRARY")
#include "verify-loaded.h"

static Bytef src[131073], dst[132000];

static size_t run(const Bytef *data, size_t len, size_t capacity, int level) {
    assert(capacity < sizeof(dst));
    size_t result = 0;
    for (int variant=0; variant<(level == -1 ? 4 : 2); ++variant) {
        memset(dst,0xa5,capacity+1);
        uLong got=capacity;
        z_size_t got_z=capacity;
        int rc;
        switch (variant) {
        case 0: rc=compress2(dst,&got,data,len,level); break;
        case 1: rc=compress2_z(dst,&got_z,data,len,level); got=got_z; break;
        case 2: rc=compress(dst,&got,data,len); break;
        default: rc=compress_z(dst,&got_z,data,len); got=got_z; break;
        }
        assert(got<=capacity);
        for (size_t i=got;i<=capacity;i++) assert(dst[i]==0xa5);
        printf("%d %zu %zu %d %d %lu\n",variant,len,capacity,level,rc,got);
        assert(fwrite(dst,1,got,stdout)==got);
        if (variant) assert(result==got);
        result=got;
    }
    return result;
}

int main(void) {
    VERIFY_LOADED(compress);
    VERIFY_LOADED(compress2);
    VERIFY_LOADED(compress_z);
    VERIFY_LOADED(compress2_z);
    size_t n=5;
    assert(compress2_z(dst,NULL,src,1,0)==Z_STREAM_ERROR);
    assert(compress_z(NULL,&n,src,1)==Z_STREAM_ERROR && n==5);
    assert(compress_z(dst,&n,NULL,1)==Z_STREAM_ERROR && n==5);
    n=0;
    assert(compress_z(NULL,&n,NULL,0)==Z_STREAM_ERROR && n==0);
    const char *value_seed = getenv("ZLIB_TEST_SEED");
    unsigned r = value_seed ? strtoul(value_seed, NULL, 10) : 1;
    for (size_t i=0;i<sizeof(src);i++) {
        r=1664525U*r+1013904223U;
        src[i]=i%91<70 ? r>>24 : i%17;
    }
    const size_t sizes[]={0,1,2,3,257,258,262,16383,32768,65535,65536,sizeof(src)};
    for (int level=-2;level<=10;level++) {
        for (unsigned i=0;i<sizeof(sizes)/sizeof(*sizes);i++) {
            size_t len=sizes[i];
            const Bytef *p=len ? src : NULL;
            size_t got=run(p,len,compressBound_z(len),level);
            run(p,len,0,level);
            run(p,len,1,level);
            run(p,len,2,level);
            if (got) {
                run(p,len,got-1,level);
                run(p,len,got,level);
            }
        }
    }
    // Test both size_t cursors crossing uInt with bounded actual work.
    size_t extent=(size_t)UINT_MAX+123;
    Bytef *large=mmap(NULL,extent,PROT_READ|PROT_WRITE,
                     MAP_ANONYMOUS|MAP_PRIVATE,-1,0);
    assert(large!=MAP_FAILED);
    run(large,extent,1,6);
    n=extent;
    assert(compress_z(large,&n,src,257)==Z_OK && n<=compressBound(257));
    printf("large %zu\n",n);
    assert(fwrite(large,1,n,stdout)==n);
    assert(munmap(large,extent)==0);
}
