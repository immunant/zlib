/* Link once against the reference. Compare the two executions line by line. */
#define _GNU_SOURCE
#define _LARGEFILE64_SOURCE 1
#include <limits.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <zlib.h>

#define EXPECT_ZLIB getenv("TEST_LIBRARY")
#include "verify-loaded.h"

static uint64_t state = UINT64_C(0x145769abcdef0987);
static uint64_t random_bits(void) {
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    return state;
}

static void sample(uLong seed, const Bytef *buf, unsigned n) {
    printf("adler %lx %u %lx %lx\n", seed, n, adler32(seed, buf, n),
           adler32_z(seed, buf, n));
    printf("crc %lx %u %lx %lx\n", seed, n, crc32(seed, buf, n),
           crc32_z(seed, buf, n));
}

static void combine(uLong first, uLong second, int64_t n) {
    printf("adler combine %lx %lx %lld %lx %lx\n", first, second, (long long)n,
           adler32_combine(first, second, n), adler32_combine64(first, second, n));
    uLong op = crc32_combine_gen64(n);
    printf("crc combine %lx %lx %lld %lx %lx %lx %lx %lx %lx\n",
           first, second, (long long)n, crc32_combine(first, second, n),
           crc32_combine64(first, second, n), crc32_combine_gen(n), op,
           crc32_combine_op(first, second, op),
           crc32_combine_op(first, second, (uint32_t)first));
}

int main(void) {
    VERIFY_LOADED(zlibVersion);
    VERIFY_LOADED(zlibCompileFlags);
    VERIFY_LOADED(zError);
    VERIFY_LOADED(adler32);
    VERIFY_LOADED(adler32_z);
    VERIFY_LOADED(adler32_combine);
    VERIFY_LOADED(adler32_combine64);
    VERIFY_LOADED(crc32);
    VERIFY_LOADED(crc32_z);
    VERIFY_LOADED(crc32_combine);
    VERIFY_LOADED(crc32_combine64);
    VERIFY_LOADED(crc32_combine_gen);
    VERIFY_LOADED(crc32_combine_gen64);
    VERIFY_LOADED(crc32_combine_op);
    VERIFY_LOADED(get_crc_table);
    const z_crc_t *table = get_crc_table();
    if (table != get_crc_table())
        return 1;
    for (unsigned i = 0; i < 256; i++)
        printf("crc table %u %lx\n", i, (uLong)table[i]);
    printf("version %s flags %lx\n", zlibVersion(), zlibCompileFlags());
    for (int error = Z_VERSION_ERROR; error <= Z_NEED_DICT; error++)
        printf("error %d %s\n", error, zError(error));

    const uLong seeds[] = {0, 1, 0xfffffff0, 0xfff0fff0, 0xffffffff, ULONG_MAX};
    const int64_t lengths[] = {INT64_MIN, -1, 0, 1, 65520, 65521, 65522,
                               INT32_MAX, UINT32_MAX, INT64_MAX};
    Bytef data[65536 + 16];
    for (unsigned i = 0; i < sizeof(data); i++)
        data[i] = (Bytef)random_bits();

    for (unsigned i = 0; i < sizeof(seeds) / sizeof(*seeds); i++) {
        sample(seeds[i], NULL, 0);
        sample(seeds[i], NULL, 16);
        for (unsigned j = 0; j < sizeof(lengths) / sizeof(*lengths); j++)
            for (unsigned k = 0; k < sizeof(seeds) / sizeof(*seeds); k++)
                combine(seeds[i], seeds[k], lengths[j]);
        for (unsigned n = 0; n <= 256; n++)
            sample(seeds[i], data + (n & 15), n);
        for (unsigned n = 5540; n <= 5564; n++)
            sample(seeds[i], data, n);
    }
    // Deterministic differential fuzzing. Exercise chained calls at
    // arbitrary split points, lengths, alignments and initial sums.
    for (unsigned i = 0; i < 4096; i++) {
        uLong first = random_bits();
        uLong second = random_bits();
        unsigned n = random_bits() % 65537;
        const Bytef *input = data + (i & 15);
        sample(first, input, n);
        unsigned cut = random_bits() % (n + 1);
        uLong a = adler32(first, input, cut);
        uLong c = crc32(first, input, cut);
        printf("split %u %lx %lx %lx %lx\n", cut, a, c,
               adler32_z(a, input + cut, n - cut), crc32_z(c, input + cut, n - cut));
        combine(first, second, (int64_t)random_bits());
    }
    return ferror(stdout) ? 1 : 0;
}
