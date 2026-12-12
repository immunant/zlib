/* Differential stream lifecycle tests. Log public fields, allocator
 * arguments, failure cleanup and the state visible from inside callbacks. */
#define _GNU_SOURCE
#define _LARGEFILE64_SOURCE 1
#include <assert.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <zlib.h>

#define EXPECT_ZLIB getenv("TEST_LIBRARY")
#include "verify-loaded.h"

static unsigned char input[8], output[8];

static void trace(const char *call, long rc, const z_stream *s) {
    printf("%s %ld in=%d,%u,%lu out=%d,%u,%lu msg=%s state=%d "
           "alloc=%d free=%d opaque=%d type=%d adler=%lx reserved=%lx\n",
           call, rc, s->next_in == input, s->avail_in, s->total_in,
           s->next_out == output, s->avail_out, s->total_out,
           s->msg == NULL ? "(null)" : s->msg, s->state != NULL,
           s->zalloc != NULL, s->zfree != NULL, s->opaque != NULL,
           s->data_type, s->adler, s->reserved);
}

#define CALL(expr) trace(#expr, (expr), &s)

struct counts {
    z_stream *stream;
    unsigned attempts;
    unsigned fail;
    void *live[8];
};

static void *allocate(void *context, unsigned n, unsigned size) {
    struct counts *c = context;
    unsigned id = ++c->attempts;
    assert(id <= 8 && c->live[id - 1] == NULL);
    printf("alloc %u %u %u\n", id, n, size);
    trace("inside alloc", 0, c->stream);
    if (id == c->fail) return NULL;
    void *p = malloc((size_t)n * size);
    assert(p);
    memset(p, 0xa5, (size_t)n * size);
    return c->live[id - 1] = p;
}

static void release(void *context, void *p) {
    struct counts *c = context;
    assert(p);
    for (unsigned i = 0; i < 8; i++) {
        if (c->live[i] == p) {
            trace("inside free", i + 1, c->stream);
            c->live[i] = NULL;
            free(p);
            return;
        }
    }
    abort();
}

static void lifecycle(int bits, unsigned fail) {
    z_stream s = {0};
    struct counts c = {.stream = &s, .fail = fail};
    s.opaque = &c;
    s.zalloc = allocate;
    s.zfree = release;
    s.msg = "before";
    s.adler = 77;
    s.data_type = 42;
    s.reserved = 82;
    s.next_in = input;
    s.next_out = output;
    s.avail_in = s.avail_out = 8;
    s.total_in = s.total_out = 17;
    printf("init %d fail %u\n", bits, fail);
    CALL(inflateInit2(&s, bits));
    if (s.state) {
        gz_header h = {.done = -1};
        CALL(inflateGetHeader(&s, &h));
        printf("header %d\n", h.done);
        CALL(inflateValidate(&s, 0));
        CALL(inflateValidate(&s, 1));
        CALL(inflateUndermine(&s, 1));
        CALL(inflatePrime(&s, 0, 1));
        CALL(inflatePrime(&s, 17, -1));
        CALL(inflatePrime(&s, 16, -1));
        CALL(inflatePrime(&s, 16, 5));
        CALL(inflatePrime(&s, 1, 1));
        CALL(inflatePrime(&s, -1, 0));
        CALL(inflateMark(&s));
        CALL(inflateSyncPoint(&s));
        CALL(inflateCodesUsed(&s));
        CALL(inflateResetKeep(&s));
        CALL(inflateReset(&s));
        CALL(inflateReset2(&s, -12));
        CALL(inflateReset2(&s, INT_MIN));
        CALL(inflateReset2(&s, 31));
        z_stream alias = s;
        trace("wrong owner", inflateReset(&alias), &alias);
        CALL(inflateEnd(&s));
    }
    CALL(inflateReset(&s));
    CALL(inflateEnd(&s));
    CALL(inflateMark(&s));
    CALL(inflateCodesUsed(&s));
    for (unsigned i = 0; i < 8; i++)
        assert(!c.live[i]);
}

static void history(z_stream *s) {
    Bytef data[32768];
    unsigned n = UINT_MAX;
    int rc = inflateGetDictionary(s, data, &n);
    trace("history", rc, s);
    assert(rc == Z_OK && n <= sizeof(data));
    printf("history bytes %u\n", n);
    for (unsigned i = 0; i < n; ++i) printf("%02x", data[i]);
    putchar('\n');
    unsigned len = 0;
    assert(inflateGetDictionary(s, NULL, &len) == Z_OK && n == len);
    assert(inflateGetDictionary(s, data, NULL) == Z_OK);
}

static void dictionaries(int bits, unsigned fail, int with_window) {
    z_stream s = {0}, copy = {0};
    struct counts c = {.stream = &s, .fail = fail};
    s.opaque = &c;
    s.zalloc = allocate;
    s.zfree = release;
    Bytef data[35000];
    for (unsigned i = 0; i < sizeof(data); ++i)
        data[i] = (Bytef)(i * 73 + i / 127);
    printf("dictionary %d %u %d\n", bits, fail, with_window);
    CALL(inflateInit2(&s, bits));
    if (!s.state) goto done;
    history(&s);
    if (with_window) {
        const unsigned lengths[] = {0, 1, 255, 10, 230, 30, 32768, 325, 35000, 27};
        for (unsigned i = 0; i < sizeof(lengths)/sizeof(*lengths); ++i) {
            int rc = inflateSetDictionary(&s, data, lengths[i]);
            trace("set", rc, &s);
            history(&s);
            if (rc != Z_OK) break;
        }
        CALL(inflateResetKeep(&s));
        history(&s);
    }
    CALL(inflateCopy(NULL, &s));
    CALL(inflateCopy(&copy, &s));
    trace("copy destination", 0, &copy);
    if (copy.state) {
        history(&copy);
        CALL(inflateReset2(&s, -13));
        history(&s);
        history(&copy);
        trace("copy reset", inflateReset(&copy), &copy);
        history(&copy);
        trace("copy end", inflateEnd(&copy), &copy);
    }
    CALL(inflateEnd(&s));
done:
    for (unsigned i = 0; i < 8; i++) assert(!c.live[i]);
}

int main(void) {
    VERIFY_LOADED(inflateGetDictionary);
    VERIFY_LOADED(inflateSetDictionary);
    VERIFY_LOADED(inflateCopy);
    for (unsigned fail = 0; fail <= 4; ++fail) {
        dictionaries(-8, fail, 1);
        dictionaries(-15, fail, 1);
        dictionaries(15, fail, 1);
        dictionaries(-15, fail, 0);
    }
    VERIFY_LOADED(inflateInit_);
    VERIFY_LOADED(inflateInit2_);
    VERIFY_LOADED(inflateResetKeep);
    VERIFY_LOADED(inflateReset);
    VERIFY_LOADED(inflateReset2);
    VERIFY_LOADED(inflatePrime);
    VERIFY_LOADED(inflateValidate);
    VERIFY_LOADED(inflateUndermine);
    VERIFY_LOADED(inflateMark);
    VERIFY_LOADED(inflateCodesUsed);
    VERIFY_LOADED(inflateSyncPoint);
    VERIFY_LOADED(inflateGetHeader);
    VERIFY_LOADED(inflateEnd);
    z_stream s = {0};
    s.msg = "before";
    s.opaque = &s;
    CALL(inflateInit_(NULL, NULL, 0));
    CALL(inflateInit(NULL));
    CALL(inflateInit_(&s, NULL, sizeof(s)));
    CALL(inflateInit_(&s, "2", sizeof(s)));
    CALL(inflateInit_(&s, ZLIB_VERSION, sizeof(s) - 1));
    CALL(inflateInit_(&s, "1", sizeof(s)));
    CALL(inflateEnd(&s));
    CALL(inflateInit(&s));
    CALL(inflateEnd(&s));
    for (int bits = -17; bits <= 49; bits++) {
        lifecycle(bits, 0);
        lifecycle(bits, 1);
    }
    lifecycle(INT_MIN, 0);
    lifecycle(INT_MAX, 0);
    return ferror(stdout) ? 1 : 0;
}
