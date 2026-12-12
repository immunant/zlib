// Replay the same input file with each implementation, comparing the complete
// public stream state, allocation trace and every byte returned on each call.
#include "trace.h"

static Bytef dictionary[] = "the quick brown fox jumps over the lazy dog";
static Bytef buf[65536], dst[65536];

// Use one allocation for both buffers, leaving enough room to ensure
// that the decoded bytes never overwrite input that is still needed.
static void in_place(int bits, unsigned len) {
    Bytef storage[10300];
    assert(len <= sizeof(storage));
    z_stream s = {0};
    assert(inflateInit2(&s, bits) == Z_OK);
    gz_header h = {0};
    if (bits == 31) {
        h.extra = h.comment = h.name = storage;
        h.extra_max = h.comm_max = h.name_max = sizeof(storage);
        assert(inflateGetHeader(&s, &h) == Z_OK);
    }
    s.next_in = storage + sizeof(storage) - len;
    memcpy(storage + sizeof(storage) - len, buf, len);
    s.next_out = storage;
    s.avail_in = len;
    s.avail_out = sizeof(storage);
    int rc = inflate(&s, Z_FINISH);
    if (rc == Z_NEED_DICT) {
        assert(inflateSetDictionary(&s, dictionary, sizeof(dictionary)) == Z_OK);
        rc = inflate(&s, Z_FINISH);
    }
    trace("in-place", rc, &s);
    assert(rc == Z_STREAM_END && s.total_out == 10000);
    assert(fwrite(storage, 1, s.total_out, stdout) == s.total_out);
    assert(inflateEnd(&s) == Z_OK);
}

static void run(int bits, unsigned len, unsigned chunk, unsigned room,
                int flush, unsigned fail, int validate) {
    if (room == 16400) {
        in_place(bits, len);
        return;
    }
    z_stream s = {0};
    struct counts c = {.stream = &s, .fail = fail};
    s.opaque = &c;
    s.zalloc = allocate;
    s.zfree = release;
    printf("run %d %u %u %u %d %u %d\n", bits, len, chunk, room, flush, fail, validate);
    CALL(inflateInit2(&s, bits));
    if (!s.state) return;
    if (!validate) CALL(inflateValidate(&s, 0));
    gz_header h = {0};
    Bytef extra[4] = {0}, name[6] = {0}, comment[9] = {0};
    h.extra = extra; h.extra_max = sizeof(extra);
    h.name = name; h.name_max = sizeof(name);
    h.comment = comment; h.comm_max = sizeof(comment);
    if (bits > 15) CALL(inflateGetHeader(&s, &h));
    s.next_in = buf;
    for (unsigned step = 0; step < 100000; step++) {
        unsigned remaining = len - (s.next_in - buf);
        s.avail_in = remaining < chunk ? remaining : chunk;
        s.next_out = dst;
        s.avail_out = room;
        int rc = inflate(&s, flush);
        trace("inflate", rc, &s);
        unsigned n = room - s.avail_out;
        assert(s.next_out == dst + n && s.next_in >= buf && s.next_in <= buf + len);
        printf("offset %td %u mark %ld codes %lu sync %d\n", s.next_in - buf,
               n, inflateMark(&s), inflateCodesUsed(&s), inflateSyncPoint(&s));
        assert(fwrite(dst, 1, n, stdout) == n);
        putchar('\n');
        if (bits > 15) {
            printf("header %d %lu %d %d %u %d %d %d %d %d ", h.text, h.time,
                   h.xflags, h.os, h.extra_len, !!h.extra, !!h.name, !!h.comment,
                   h.hcrc, h.done);
            for (unsigned i=0;i<sizeof(extra);i++) printf("%02x",extra[i]);
            for (unsigned i=0;i<sizeof(name);i++) printf("%02x",name[i]);
            for (unsigned i=0;i<sizeof(comment);i++) printf("%02x",comment[i]);
            putchar('\n');
        }
        if (rc == Z_NEED_DICT) {
            CALL(inflateSetDictionary(&s, dictionary, 3));
            rc = inflateSetDictionary(&s, dictionary, sizeof(dictionary));
            trace("set", rc, &s);
            if (!rc) continue;
        }
        if (step == 0 && rc == Z_OK && room == 510) {
            z_stream copy = {0};
            assert(inflateCopy(&copy, &s) == Z_OK);
            copy.avail_in = len - (copy.next_in - buf);
            copy.next_out = dst;
            copy.avail_out = sizeof(dst);
            int result = inflate(&copy, Z_FINISH);
            trace("resume copy", result, &copy);
            unsigned got = sizeof(dst) - copy.avail_out;
            assert(fwrite(dst, 1, got, stdout) == got);
            assert(inflateEnd(&copy) == Z_OK);
        }
        if (rc == Z_MEM_ERROR) CALL(inflate(&s, flush));
        if (rc != Z_OK && !(rc == Z_BUF_ERROR && flush == Z_FINISH && n)) break;
        if (step == 99999) abort();
    }
    CALL(inflateEnd(&s));
    for (int i=0; i<8; i++) assert(!c.live[i]);
}

int main(void) {
    VERIFY_LOADED(inflate);
    assert(inflate(NULL, 0) == Z_STREAM_ERROR);
    z_stream s = {0};
    assert(inflateInit(&s) == Z_OK);
    assert(inflate(&s, 0) == Z_STREAM_ERROR);
    s.next_out = dst;
    s.avail_in = 1;
    assert(inflate(&s, 0) == Z_STREAM_ERROR);
    s.avail_in = 0;
    CALL(inflate(&s, 0));
    CALL(inflateEnd(&s));
    int args[7];
    while (fread(args, sizeof(args), 1, stdin)) {
        assert((unsigned)args[1] <= sizeof(buf));
        assert(fread(buf, 1, args[1], stdin) == (unsigned)args[1]);
        run(args[0], args[1], args[2], args[3], args[4], args[5], args[6]);
    }
    assert(feof(stdin));
}
