// Compare caller-visible lengths and every byte written by the four wrappers.
#define _GNU_SOURCE
#include <assert.h>
#include <string.h>
#include <limits.h>
#include <sys/mman.h>
#include <zlib.h>
#define EXPECT_ZLIB getenv("TEST_LIBRARY")
#include "verify-loaded.h"

static Bytef src[65540], dst[65537];

static void run(const Bytef *input, size_t len, size_t capacity) {
    assert(capacity < sizeof(dst));
    for (unsigned variant=0; variant<4; ++variant) {
        memset(dst, 0xa5, capacity+1);
        Bytef *out = capacity ? dst : NULL;
        uLong got = capacity, used = len;
        z_size_t got_z = capacity, used_z = len;
        int rc;
        switch (variant) {
        case 0:
            rc = uncompress(out, &got, input, len);
            break;
        case 1:
            rc = uncompress2(out, &got, input, &used);
            break;
        case 2:
            rc = uncompress_z(out, &got_z, input, len);
            got = got_z;
            break;
        default:
            rc = uncompress2_z(out, &got_z, input, &used_z);
            got = got_z;
            used = used_z;
            break;
        }
        assert(got <= capacity && used <= len);
        for (size_t i=got; i<=capacity; ++i) assert(dst[i] == 0xa5);
        printf("%u %zu %zu %d %lu %lu\n",variant,len,capacity,rc,used,got);
        assert(fwrite(dst, 1, got, stdout) == got);
        putchar('\n');
    }
}

int main(void) {
    VERIFY_LOADED(uncompress);
    VERIFY_LOADED(uncompress2);
    VERIFY_LOADED(uncompress_z);
    VERIFY_LOADED(uncompress2_z);
    z_size_t length = 1, space = 1;
    assert(uncompress2_z(dst,NULL,src,&length) == Z_STREAM_ERROR);
    assert(uncompress2_z(dst,&space,src,NULL) == Z_STREAM_ERROR);
    assert(uncompress2_z(NULL,&space,src,&length) == Z_STREAM_ERROR);
    assert(uncompress2_z(dst,&space,NULL,&length) == Z_STREAM_ERROR);
    assert(length == 1 && space == 1);
    run(NULL, 0, 0);
    run(NULL, 0, 1);
    const Bytef empty[] = {120,156,3,0,0,0,0,1};
    run(empty,sizeof(empty),0);
    run(empty,sizeof(empty),1);
    // Exercise an input and output capacity beyond uInt without committing
    // more than a page per mapping. Only the first nine bytes are consumed.
    const Bytef one[] = {120,156,99,0,0,0,1,0,1};
    size_t extent = (size_t)UINT_MAX + 123;
    Bytef *large = mmap(NULL, 2*extent, PROT_READ|PROT_WRITE,
                        MAP_ANONYMOUS|MAP_PRIVATE, -1, 0);
    assert(large != MAP_FAILED);
    memcpy(large,one,sizeof(one));
    length = space = extent;
    large[extent] = 0xff;
    assert(uncompress2_z(large+extent,&space,large,&length) == Z_OK);
    assert(length == sizeof(one) && space == 1 && large[extent] == 0);
    assert(munmap(large, 2*extent) == 0);
    int args[7];
    while (fread(args,sizeof(args),1,stdin)) {
        size_t len = args[1];
        assert(len <= sizeof(src)-4);
        assert(fread(src,1,len,stdin) == len);
        run(src,len,args[3]);
        if (args[0] == 15 && args[3] == 16400) {
            for (unsigned n=9999; n<=10001; ++n)
                run(src,len,n);
            memset(src+len,0xee,4);
            run(src,len+4,sizeof(dst)-1);
            run(src,len+4,0);
        }
    }
    assert(feof(stdin));
}
