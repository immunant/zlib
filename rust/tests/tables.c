// Standalone private table comparison. Reuse the Linux worker clock and RSS.
#define main library_worker
#include "../../bench/worker.c"
#undef main
#include "zutil.h"
#include "inftrees.h"
#ifndef RUST_TABLE
#include "inffixed.h"
#else
extern int rust_table(unsigned, const unsigned short *, unsigned, unsigned *,
                      code *, unsigned short *);
#endif

struct sample {
    unsigned kind, count, root;
    unsigned short lens[288];
};
static unsigned short work[288];
static code table[ENOUGH];

static int build(struct sample *s, unsigned *bits) {
    *bits = s->root;
#ifdef RUST_TABLE
    return rust_table(s->kind, s->lens, s->count, bits, table, work);
#else
    if (s->kind == 3) {
        memcpy(table, lenfix, sizeof(lenfix));
        memcpy(table + 512, distfix, sizeof(distfix));
        return 544;
    }
    code *next = table;
    int rc = inflate_table(s->kind, s->lens, s->count, &next, bits, work);
    return rc ? (rc == 1 ? -2 : -1) : (int)(next - table);
#endif
}

int main(int argc, char **argv) {
    CHECK(argc == 5 || argc == 6);
    size_t bytes;
    struct sample *samples = (void *)read_file(argv[3], &bytes);
    CHECK(bytes && bytes % sizeof(*samples) == 0);
    size_t count = bytes / sizeof(*samples);
    unsigned bits;
    if (argc == 6) {
        FILE *out = fopen(argv[4], "wb");
        CHECK(out);
        for (size_t i = 0; i < count; ++i) {
            int n = build(samples + i, &bits);
            CHECK(fwrite(&n, sizeof(n), 1, out) == 1);
            CHECK(fwrite(&bits, sizeof(bits), 1, out) == 1);
            if (n > 0)
                CHECK(fwrite(table, sizeof(code), n, out) == (unsigned)n);
        }
        CHECK(!fclose(out));
        return 0;
    }
    unsigned repeats;
    while (scanf("%u", &repeats) == 1 && repeats) {
        uint64_t start = now();
        for (unsigned j = 0; j < repeats; ++j)
            for (size_t i = 0; i < count; ++i)
                build(samples + i, &bits);
        printf("%llu\n", (unsigned long long)(now() - start));
        fflush(stdout);
    }
    printf("%ld 0\n", peak_kib());
    free(samples);
    return 0;
}
