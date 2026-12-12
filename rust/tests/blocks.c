// Standalone tests of trees.c with synthetic tokens and shared worker timing.
#define main library_worker
#include "../../bench/worker.c"
#undef main
#include "deflate.h"

struct token { unsigned short dist; unsigned char lc, pad; };
struct sample { unsigned count, flags; struct token tokens[]; };
static unsigned char buf[65536], block_raw[16384];
static unsigned result[5];
#ifdef RUST_TABLE
static _Alignas(16) unsigned char storage[8192];
extern void rust_block(void *, unsigned char *, unsigned char *, struct sample *, unsigned *);
#else
static deflate_state state;
static z_stream block_stream;
#endif

static struct sample *encode(struct sample *sample) {
    unsigned n = sample->count, f = sample->flags;
    if (f & 16)
        for (unsigned i = 0; i < n; i++)
            block_raw[i] = sample->tokens[i].lc;
#ifdef RUST_TABLE
    rust_block(storage, buf, block_raw, sample, result);
#else
    deflate_state *s = &state;
    s->strm = &block_stream;
    s->strm->data_type = Z_UNKNOWN;
    s->pending_buf = buf;
    s->pending = 0;
    s->sym_buf = buf + 16384;
    s->sym_end = 16383 * 3;
    s->strategy = f & 2 ? Z_FIXED : 0;
    s->level = f & 32 ? 0 : 6;
    _tr_init(s);
    if (s->level)
        for (unsigned i = 0; i < n; i++) {
            struct token t = sample->tokens[i];
            int full;
            if (t.dist)
                _tr_tally_dist(s, t.dist, t.lc, full)
            else
                _tr_tally_lit(s, t.lc, full)
            (void)full;
        }
    _tr_flush_block(s, f & 16 ? (char *)block_raw : NULL, n, f & 1);
    if (f & 4) _tr_align(s);
    if (f & 8) _tr_flush_bits(s);
    result[0] = s->pending;
    result[1] = s->bi_buf;
    result[2] = s->bi_valid;
    result[3] = s->bi_used;
    result[4] = block_stream.data_type;
#endif
    return (void *)(sample->tokens + n);
}

static void block_batch(struct sample *samples, size_t bytes, FILE *out) {
    struct sample *s = samples;
    while ((unsigned char *)s < (unsigned char *)samples + bytes) {
        size_t left = bytes - ((unsigned char *)s - (unsigned char *)samples);
        CHECK(left >= sizeof(*s));
        CHECK(s->count < 16384 && s->count <= (left - sizeof(*s)) / sizeof(struct token));
        s = encode(s);
        if (out) {
            CHECK(fwrite(result, sizeof(result), 1, out) == 1);
            CHECK(fwrite(buf, 1, result[0], out) == result[0]);
        }
    }
}

int main(int argc, char **argv) {
    CHECK(argc == 5 || argc == 6);
    size_t bytes;
    struct sample *samples = (void *)read_file(argv[3], &bytes);
    if (argc == 6) {
        FILE *out = fopen(argv[4], "wb");
        CHECK(out);
        block_batch(samples, bytes, out);
        CHECK(!fclose(out));
        return 0;
    }
    unsigned repeats;
    while (scanf("%u", &repeats) == 1 && repeats) {
        uint64_t start = now();
        for (unsigned j = 0; j < repeats; ++j)
            block_batch(samples, bytes, NULL);
        printf("%llu\n", (unsigned long long)(now() - start));
        fflush(stdout);
    }
    printf("%ld 0\n", peak_kib());
    free(samples);
    return 0;
}
