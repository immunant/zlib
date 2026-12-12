// The reference build omits both functions. Compare against explicit
// writes of the expected bytes through the original gzip implementation.
#define _GNU_SOURCE
#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <string.h>
#include <unistd.h>
#include <zlib.h>
#define EXPECT_ZLIB getenv("TEST_LIBRARY")
#include "verify-loaded.h"
#pragma weak gzprintf
#pragma weak gzvprintf

static int via_list(gzFile file, const char *fmt, ...) {
    va_list args;
    va_start(args, fmt);
    int n = gzvprintf(file, fmt, args);
    va_end(args);
    return n;
}

static void run(const char *mode) {
    char path[] = "/tmp/formatted-XXXXXX";
    int fd = mkstemp(path);
    assert(fd >= 0);
    gzFile f = gzdopen(fd, mode);
    assert(f && !gzbuffer(f, 16));
    assert(gzseek(f, 3, SEEK_SET) == 3);
    for (int i = 0; i < 100; i++) {
        if (gzprintf) {
            assert(gzprintf(f, "%s:%04d", "test", 12) == 9);
            assert(via_list(f, "%c%.2f", 0, 1.25) == 5);
            assert(gzprintf(f, "%016d", 0) == 0);
            assert(via_list(f, "%s", "") == 0);
            assert(gzprintf(f, "%015d", 0) == 15);
        } else {
            assert(gzwrite(f, "test:0012\0001.25", 14) == 14);
            assert(gzwrite(f, "000000000000000", 15) == 15);
        }
        assert(gzputc(f, 'x') == 'x');
        printf("%ld\n", (long)gztell(f));
        if (i % 23 == 0) assert(gzflush(f, Z_SYNC_FLUSH) == Z_OK);
    }
    assert(gzclose(f) == Z_OK);
    FILE *raw = fopen(path, "rb");
    assert(raw);
    int ch;
    while ((ch = getc(raw)) != EOF) putchar(ch);
    assert(!ferror(raw) && !fclose(raw));
    f = gzopen(path, "r");
    assert(f);
    if (gzprintf) assert(gzprintf(f, "%d", 1) == Z_STREAM_ERROR);
    assert(!gzclose(f) && !unlink(path));
}

static void stalled(void) {
    int p[2];
    char buf[4096] = {0};
    assert(!pipe2(p, O_NONBLOCK));
    while (write(p[1], buf, sizeof(buf)) > 0) {}
    assert(errno == EAGAIN);
    gzFile f = gzdopen(p[1], "wTN");
    assert(f && !gzbuffer(f, 8));
    assert(gzprintf(f, "1234567") == 7);
    assert(gzprintf(f, "890") == 3);
    assert(gzprintf(f, "retry") == Z_BUF_ERROR && gztell(f) == 10);
    while (read(p[0], buf, sizeof(buf)) > 0) {}
    assert(errno == EAGAIN);
    assert(gzprintf(f, "retry") == 5 && gzclose(f) == Z_OK);
    assert(read(p[0], buf, sizeof(buf)) == 15);
    assert(!memcmp(buf, "1234567890retry", 15) && !close(p[0]));
}

int main(void) {
    VERIFY_LOADED(gzwrite);
    if (!strcmp(getenv("ZLIB_TEST_VARIANT"), "rust")) {
        VERIFY_LOADED(gzprintf);
        VERIFY_LOADED(gzvprintf);
        stalled();
        assert(via_list(NULL, "%s", "test") == Z_STREAM_ERROR);
    } else assert(!gzprintf && !gzvprintf);
    run("w6");
    run("wT");
}
