// Deterministic call-by-call replay with nonzero allocator fill and split I/O.
#include "trace.h"

static Bytef data[196610], dest[131072], name[1026], comment[1550];
static unsigned seed = 1;

static unsigned draw(void) {
    seed = 1664525U * seed + 1013904223U;
    return seed >> 8;
}

static int step(z_stream *s, int flush, unsigned room) {
    unsigned pending;
    int bits, used;
    s->next_out = dest;
    s->avail_out = room;
    int rc = deflate(s, flush);
    trace("deflate", rc, s);
    assert(deflatePending(s, &pending, &bits) == Z_OK);
    assert(deflateUsed(s, &used) == Z_OK);
    printf("flush=%d pending=%u bits=%d used=%d in=%td out=%td\n",
           flush, pending, bits, used, s->next_in - data, s->next_out - dest);
    assert(s->avail_out <= room && s->next_out == dest + room - s->avail_out);
    assert(fwrite(dest, 1, room - s->avail_out, stdout) == room - s->avail_out);
    putchar('\n');
    return rc;
}

static void run(unsigned id, int bits, int level, int memory, int strategy,
                unsigned len, unsigned chunk, unsigned room) {
    z_stream s = {0};
    struct counts c = {.stream = &s};
    s.zalloc = allocate;
    s.zfree = release;
    s.opaque = &c;
    s.next_in = data;
    s.next_out = dest;
    printf("case %u %d %d %d %d %u %u %u\n",
           id, bits, level, memory, strategy, len, chunk, room);
    CALL(deflateInit2(&s, level, Z_DEFLATED, bits, memory, strategy));
    assert(s.state);
    gz_header h = {.text = 1, .time = 0x12345678, .os = 13, .extra = data,
                   .extra_len = 1031, .name = name, .comment = comment, .hcrc = 1};
    // End the comment exactly at the buffer boundary before writing HCRC.
    if (id == 321) h.extra_len = 484;
    if (bits > 15 && id % 2) {
        CALL(deflateSetHeader(&s, &h));
    } else if (bits <= 15 && id % 7 == 0) {
        CALL(deflateSetDictionary(&s, data + 8192, 34567));
    }
    unsigned pos = 0;
    int rc = 0;
    for (unsigned calls = 0; calls < 50000; calls++) {
        if (s.avail_in == 0) {
            s.avail_in = len - pos < chunk ? len - pos : chunk;
            pos += s.avail_in;
        }
        int flush = pos == len ? Z_FINISH :
            (id % 3 == 0 && calls % 7 == 1 ? (int[]){1,2,3,5}[draw()%4] : 0);
        unsigned out = calls < 5 ? calls + 1 : room;
        rc = step(&s, flush, out);
        if (rc == Z_STREAM_END) break;
        assert(rc == Z_OK || rc == Z_BUF_ERROR);
        if (calls == 3 && id % 11 == 0) {
            z_stream copy = {0};
            c.stream = &copy;
            CALL(deflateCopy(&copy, &s));
            assert(copy.state);
            step(&copy, Z_FINISH, 65536);
            trace("end copy", deflateEnd(&copy), &copy);
            c.stream = &s;
        }
    }
    assert(rc == Z_STREAM_END && s.next_in == data + len);
    step(&s, Z_FINISH, 1);
    step(&s, Z_NO_FLUSH, 1);
    s.avail_in = 1;
    step(&s, Z_FINISH, 1);
    CALL(deflateResetKeep(&s));
    s.next_in = data;
    s.avail_in = 2048;
    step(&s, Z_FINISH, 65536);
    CALL(deflateEnd(&s));
    for (unsigned i = 0; i < 12; i++) assert(!c.live[i]);
}

int main(void) {
    VERIFY_LOADED(deflate);
    VERIFY_LOADED(deflateInit2_);
    VERIFY_LOADED(deflateEnd);
    assert(deflate(NULL, Z_FINISH) == Z_STREAM_ERROR);
    z_stream s = {0};
    CALL(deflateInit(&s, 6));
    CALL(deflate(&s, -1));
    CALL(deflate(&s, 6));
    CALL(deflate(&s, 0));
    s.next_out = output;
    s.avail_in = 1;
    CALL(deflate(&s, 0));
    s.next_in = input;
    CALL(deflate(&s, 0));
    CALL(deflateEnd(&s));
    s.next_in = data;
    s.avail_in = 0;
    CALL(deflateInit(&s, 6));
    step(&s, Z_NO_FLUSH, 17);
    step(&s, Z_NO_FLUSH, 17);
    step(&s, Z_SYNC_FLUSH, 5);
    step(&s, Z_BLOCK, 17);
    step(&s, Z_BLOCK, 17);
    step(&s, Z_FINISH, 17);
    CALL(deflateEnd(&s));
    const char *value_seed = getenv("ZLIB_TEST_SEED");
    seed = value_seed ? strtoul(value_seed, NULL, 10) : 1;
    memset(name, 'n', sizeof(name)-1);
    memset(comment, 'c', sizeof(comment)-1);
    for (unsigned i=0; i<sizeof(data); i++) {
        unsigned value = draw();
        data[i] = i%4096 < 1200 ? value : i%4096 < 2200 ? i/123 : value%7;
    }
    for (unsigned i=0; i<320; i++) {
        int width = 9 + draw()%7;
        int bits = (int[]){width, -width, width + 16}[i%3];
        unsigned len = (unsigned[]){0, 2, 258, 512, 3456, 19001, 66001, 196608}[i%8];
        unsigned chunk = (unsigned[]){137, 262, 4096, 32768, 196608}[draw()%5];
        unsigned room = (unsigned[]){97, 512, 4096, 32768, 131072}[draw()%5];
        run(i, bits, i%10, 1 + draw()%9, draw()%5, len, chunk, room);
    }
    run(324, -9, 6, 1, 0, 66001, 113, 87);
    run(327, 25, 1, 2, 1, 66001, 192, 131);
    run(321, 31, 6, 1, 0, 4096, 27, 1);
    run(322, 15, 0, 1, 0, 8192, 113, 1);
    run(323, -15, 9, 9, 0, 8192, 1, 3);
}
