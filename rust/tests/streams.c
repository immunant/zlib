// Only the pinned reference compressor prepares differential fixtures.
#define _GNU_SOURCE
#include <assert.h>
#include <zlib.h>
#define EXPECT_ZLIB getenv("TEST_LIBRARY")
#include "verify-loaded.h"

int main(void) {
    VERIFY_LOADED(deflate);
    Bytef data[10000], compressed[20000];
    Bytef dict[] = "the quick brown fox jumps over the lazy dog";
    for (unsigned i=0; i<sizeof(data); ++i)
        data[i] = i%127 < 93 ? dict[i % sizeof(dict)] : (Bytef)(i*i+i/3);
    for (int bits = -15; bits <= 31; bits = bits == -15 ? 15 : bits+16) {
        for (int test=0;test<4;test++) {
            z_stream s = {0};
            assert(deflateInit2(&s, test == 0 ? 0 : 6, 8, bits, 8,
                                test == 1 ? Z_FIXED : Z_DEFAULT_STRATEGY) == Z_OK);
            gz_header h = {0};
            if (test==3 && bits==31) {
                h.text=1; h.time=0xabcdef12; h.os=13; h.hcrc=1;
                h.extra=dict; h.extra_len=12;
                h.name=dict; h.comment=dict+4;
                assert(deflateSetHeader(&s,&h)==Z_OK);
            }
            if (test==3 && bits==15)
                assert(deflateSetDictionary(&s,dict,sizeof(dict))==Z_OK);
            s.next_in=data;
            s.avail_in=sizeof(data);
            s.next_out=compressed;
            s.avail_out=sizeof(compressed);
            assert(deflate(&s,Z_FINISH)==Z_STREAM_END);
            printf("%d %lu\n",bits,s.total_out);
            assert(fwrite(compressed,1,s.total_out,stdout)==s.total_out);
            assert(deflateEnd(&s)==Z_OK);
        }
    }
}
