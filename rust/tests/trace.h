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
    void *live[12];
};

static void *allocate(void *context, unsigned n, unsigned size) {
    struct counts *c = context;
    unsigned id = ++c->attempts;
    assert(id <= 12 && c->live[id - 1] == NULL);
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
    for (unsigned i = 0; i < 12; i++) {
        if (c->live[i] == p) {
            trace("inside free", i + 1, c->stream);
            c->live[i] = NULL;
            free(p);
            return;
        }
    }
    abort();
}
