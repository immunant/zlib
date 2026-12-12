// Linux benchmark worker. Load exactly one library per process and workload.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <zlib.h>

#define CHECK(expr)                                                                            \
    do {                                                                                       \
        if (!(expr)) {                                                                         \
            fprintf(stderr, "%s:%d failed: %s\n", __FILE__, __LINE__, #expr);                  \
            exit(1);                                                                           \
        }                                                                                      \
    } while (0)

static void *library;
static struct stat identity;

static void *resolve(const char *name) {
    void *p = dlsym(library, name);
    Dl_info info;
    struct stat s;
    if (!p)
        fprintf(stderr, "%s\n", dlerror());
    CHECK(p && dladdr(p, &info) && !stat(info.dli_fname, &s));
    CHECK(s.st_dev == identity.st_dev && s.st_ino == identity.st_ino);
    return p;
}

#define DECLARE(name) static __typeof__(&name) fn_##name
#define LOAD(name) fn_##name = resolve(#name)
DECLARE(deflateInit2_);
DECLARE(deflate);
DECLARE(deflateEnd);
DECLARE(deflatePrime);
DECLARE(deflateParams);
DECLARE(deflateSetDictionary);
DECLARE(deflateGetDictionary);
DECLARE(deflateCopy);
DECLARE(deflateReset);
DECLARE(deflateResetKeep);
DECLARE(deflateBound_z);
DECLARE(deflateBound);
DECLARE(deflatePending);
DECLARE(deflateUsed);
DECLARE(deflateTune);
DECLARE(deflateSetHeader);
DECLARE(compressBound_z);
DECLARE(compressBound);
DECLARE(inflateInit2_);
DECLARE(inflate);
DECLARE(inflateEnd);
DECLARE(inflateReset);
DECLARE(inflateSync);
DECLARE(compress);
DECLARE(compress2);
DECLARE(compress_z);
DECLARE(compress2_z);
DECLARE(uncompress);
DECLARE(uncompress2);
DECLARE(uncompress_z);
DECLARE(uncompress2_z);
DECLARE(inflateBackInit_);
DECLARE(inflateBack);
DECLARE(inflateBackEnd);
DECLARE(inflateSetDictionary);
DECLARE(inflateGetDictionary);
DECLARE(inflateCopy);
DECLARE(gzdopen);
DECLARE(gzbuffer);
DECLARE(gzread);
DECLARE(gzwrite);
DECLARE(gzclose);

static size_t live, peak;
typedef union {
    size_t size;
    max_align_t alignment;
} header;

static void *track_alloc(void *opaque, uInt count, uInt width) {
    (void)opaque;
    size_t n = (size_t)count * width;
    CHECK(n <= SIZE_MAX - sizeof(header));
    header *p = malloc(sizeof(header) + n);
    CHECK(p);
    p->size = n;
    live += n;
    if (live > peak)
        peak = live;
    return p + 1;
}

static void track_free(void *opaque, void *ptr) {
    (void)opaque;
    if (!ptr)
        return;
    header *p = (header *)ptr - 1;
    CHECK(live >= p->size);
    live -= p->size;
    free(p);
}

enum { CHUNK = 32768 };
static unsigned char *input, *output, *expected;
static size_t input_len, capacity, expected_len;
static int level, writing, tracking;
static int fd = -1;
static __typeof__(&adler32) checksum;
static size_t (*operation)(void);

static size_t encoder_lifecycle(void) {
    z_stream s = {0};
    gz_header h = {0};
    if (tracking) {
        s.zalloc = track_alloc;
        s.zfree = track_free;
    }
    int bits = level % 3 == 0 ? 31 : level % 3 == 1 ? -15 : 15;
    CHECK(fn_deflateInit2_(&s, 6, Z_DEFLATED, bits, level, Z_DEFAULT_STRATEGY,
                           ZLIB_VERSION, sizeof(s)) == Z_OK);
    if (bits == 31) {
        h.name = (Bytef *)"data";
        h.hcrc = 1;
        CHECK(fn_deflateSetHeader(&s, &h) == Z_OK);
    }
    unsigned pending;
    int valid, used;
    CHECK(fn_deflateTune(&s, 4, 5, 16, 8) == Z_OK);
    CHECK(fn_deflatePending(&s, &pending, &valid) == Z_OK);
    CHECK(fn_deflateUsed(&s, &used) == Z_OK);
    CHECK(!pending && !valid && !used);
    size_t result[] = {
        fn_deflateBound_z(&s, CHUNK), fn_deflateBound(&s, CHUNK),
        fn_compressBound_z(CHUNK), fn_compressBound(CHUNK)
    };
    CHECK(fn_deflateResetKeep(&s) == Z_OK);
    CHECK(fn_deflateReset(&s) == Z_OK);
    CHECK(fn_deflateEnd(&s) == Z_OK && !s.state);
    memcpy(output, result, sizeof(result));
    return sizeof(result);
}

static size_t lifecycle(void) {
    z_stream s = {0};
    if (tracking) {
        s.zalloc = track_alloc;
        s.zfree = track_free;
    }
    CHECK(fn_inflateInit2_(&s, level, ZLIB_VERSION, sizeof(s)) == Z_OK);
    CHECK(fn_inflateReset(&s) == Z_OK);
    CHECK(fn_inflateEnd(&s) == Z_OK && !s.state);
    memcpy(output, &s.adler, sizeof(s.adler));
    return sizeof(s.adler);
}

static size_t synchronize(void) {
    z_stream s = {0};
    if (tracking) {
        s.zalloc = track_alloc;
        s.zfree = track_free;
    }
    CHECK(fn_inflateInit2_(&s, -15, ZLIB_VERSION, sizeof(s)) == Z_OK);
    int rc;
    do {
        CHECK(s.total_in < input_len);
        s.next_in = input + s.total_in;
        size_t left = input_len - s.total_in;
        s.avail_in = left > CHUNK ? CHUNK : left;
        rc = fn_inflateSync(&s);
        CHECK(rc == Z_OK || (rc == Z_DATA_ERROR && !s.avail_in));
    } while (rc != Z_OK);
    memcpy(output, &s.total_in, sizeof(s.total_in));
    CHECK(fn_inflateEnd(&s) == Z_OK);
    return sizeof(s.total_in);
}

static size_t encoder_dictionary(void) {
    z_stream s = {0}, copy;
    unsigned len;
    if (tracking) {
        s.zalloc = track_alloc;
        s.zfree = track_free;
    }
    CHECK(fn_deflateInit2_(&s, 6, Z_DEFLATED, 15, 8, Z_DEFAULT_STRATEGY,
                           ZLIB_VERSION, sizeof(s)) == Z_OK);
    CHECK(fn_deflateSetDictionary(&s, input, input_len) == Z_OK);
    CHECK(fn_deflateCopy(&copy, &s) == Z_OK);
    CHECK(fn_deflateGetDictionary(&copy, output, &len) == Z_OK);
    CHECK(fn_deflateEnd(&copy) == Z_OK);
    CHECK(fn_deflateEnd(&s) == Z_OK);
    return len;
}

static size_t dictionary(void) {
    z_stream s = {0}, copy;
    unsigned len;
    if (tracking) {
        s.zalloc = track_alloc;
        s.zfree = track_free;
    }
    CHECK(fn_inflateInit2_(&s, -15, ZLIB_VERSION, sizeof(s)) == Z_OK);
    CHECK(fn_inflateSetDictionary(&s, input, input_len) == Z_OK);
    CHECK(fn_inflateCopy(&copy, &s) == Z_OK);
    CHECK(fn_inflateGetDictionary(&copy, output, &len) == Z_OK);
    CHECK(fn_inflateEnd(&copy) == Z_OK);
    CHECK(fn_inflateEnd(&s) == Z_OK);
    return len;
}

static unsigned pull(void *opaque, z_const unsigned char **buf) {
    size_t *at = opaque;
    size_t left = input_len - *at;
    unsigned n = left > CHUNK ? CHUNK : left;
    *buf = input + *at;
    *at += n;
    return n;
}

static int push(void *opaque, unsigned char *buf, unsigned n) {
    size_t *at = opaque;
    CHECK(n <= capacity - *at);
    memcpy(output + *at, buf, n);
    *at += n;
    return 0;
}

static size_t callback_stream(void) {
    unsigned char window[CHUNK];
    z_stream s = {0};
    if (tracking) {
        s.zalloc = track_alloc;
        s.zfree = track_free;
    }
    size_t in = 0, out = 0;
    CHECK(fn_inflateBackInit_(&s, 15, window, ZLIB_VERSION, sizeof(s)) == Z_OK);
    CHECK(fn_inflateBack(&s, pull, &in, push, &out) == Z_STREAM_END);
    CHECK(in == input_len && !s.avail_in);
    CHECK(fn_inflateBackEnd(&s) == Z_OK);
    return out;
}

static size_t encode_once(void) {
    static unsigned variant;
    uLong got = capacity;
    z_size_t got_z = capacity;
    switch (variant++ % (level == 6 ? 4 : 2)) {
    case 0:
        CHECK(fn_compress2(output, &got, input, input_len, level) == Z_OK);
        return got;
    case 1:
        CHECK(fn_compress2_z(output, &got_z, input, input_len, level) == Z_OK);
        return got_z;
    case 2:
        CHECK(fn_compress(output, &got, input, input_len) == Z_OK);
        return got;
    default:
        CHECK(fn_compress_z(output, &got_z, input, input_len) == Z_OK);
        return got_z;
    }
}

static size_t one_shot(void) {
    static unsigned variant;
    uLong got = expected_len, used = input_len;
    z_size_t got_z = expected_len, used_z = input_len;
    switch (variant++ % 4) {
    case 0:
        CHECK(fn_uncompress(output, &got, input, used) == Z_OK);
        return got;
    case 1:
        CHECK(fn_uncompress2(output, &got, input, &used) == Z_OK && used == input_len);
        return got;
    case 2:
        CHECK(fn_uncompress_z(output, &got_z, input, used_z) == Z_OK);
        return got_z;
    default:
        CHECK(fn_uncompress2_z(output, &got_z, input, &used_z) == Z_OK && used_z == input_len);
        return got_z;
    }
}

static size_t params(void) {
    z_stream s = {0};
    if (tracking) {
        s.zalloc = track_alloc;
        s.zfree = track_free;
    }
    CHECK(fn_deflateInit2_(&s, 1, Z_DEFLATED, -15, 8, 0,
                           ZLIB_VERSION, sizeof(s)) == Z_OK);
    CHECK(fn_deflatePrime(&s, 11, 0x315) == Z_OK);
    s.next_out = output;
    s.avail_out = capacity;
    const int levels[] = {1, 6, 0, 6};
    for (unsigned i = 0; i < 4; ++i) {
        CHECK(fn_deflateParams(&s, levels[i], i == 1 ? Z_FILTERED : 0) == Z_OK);
        size_t end = input_len * (i+1) / 4;
        while (s.total_in < end) {
            s.next_in = input + s.total_in;
            s.avail_in = end - s.total_in > CHUNK ? CHUNK : end - s.total_in;
            CHECK(fn_deflate(&s, Z_NO_FLUSH) == Z_OK && !s.avail_in);
        }
    }
    CHECK(fn_deflate(&s, Z_FINISH) == Z_STREAM_END);
    CHECK(fn_deflateEnd(&s) == Z_OK);
    return s.total_out;
}

static int raw;

static size_t stream(void) {
    z_stream s = {0};
    if (tracking) {
        s.zalloc = track_alloc;
        s.zfree = track_free;
    }
    int rc = writing ? fn_deflateInit2_(&s, level, Z_DEFLATED, raw ? -15 : 15, 8, Z_DEFAULT_STRATEGY,
                                        ZLIB_VERSION, sizeof(s))
                     : fn_inflateInit2_(&s, 15, ZLIB_VERSION, sizeof(s));
    CHECK(rc == Z_OK);
    size_t supplied = 0;
    do {
        if (!s.avail_in && supplied < input_len) {
            s.next_in = input + supplied;
            s.avail_in = input_len - supplied > CHUNK ? CHUNK : input_len - supplied;
            supplied += s.avail_in;
        }
        CHECK(s.total_out <= capacity - CHUNK);
        s.next_out = output + s.total_out;
        s.avail_out = CHUNK;
        uLong before = s.total_in;
        rc = writing ? fn_deflate(&s, supplied == input_len ? Z_FINISH : Z_NO_FLUSH)
                     : fn_inflate(&s, Z_NO_FLUSH);
        CHECK(rc == Z_STREAM_END ||
              (rc == Z_OK && (s.total_in != before || s.avail_out != CHUNK)));
    } while (rc != Z_STREAM_END);
    CHECK(s.total_in == input_len);
    size_t n = s.total_out;
    CHECK((writing ? fn_deflateEnd(&s) : fn_inflateEnd(&s)) == Z_OK);
    return n;
}

static size_t gzip_io(void) {
    if (writing)
        CHECK(ftruncate(fd, 0) == 0);
    CHECK(lseek(fd, 0, SEEK_SET) == 0);
    gzFile file = fn_gzdopen(dup(fd), writing ? "wb6" : "rb");
    CHECK(file && fn_gzbuffer(file, CHUNK) == 0);
    size_t pos = 0;
    if (writing) {
        while (pos < input_len) {
            int n = input_len - pos > CHUNK ? CHUNK : input_len - pos;
            CHECK(fn_gzwrite(file, input + pos, n) == n);
            pos += n;
        }
    } else {
        for (;;) {
            CHECK(pos <= capacity - CHUNK);
            int n = fn_gzread(file, output + pos, CHUNK);
            CHECK(n >= 0);
            if (!n)
                break;
            pos += n;
        }
    }
    CHECK(fn_gzclose(file) == Z_OK);
    return pos;
}

static size_t sum(void) {
    uLong value = checksum(0, Z_NULL, 0);
    for (size_t pos = 0; pos < input_len; pos += CHUNK)
        value = checksum(value, input + pos, input_len - pos > CHUNK ? CHUNK : input_len - pos);
    memcpy(output, &value, sizeof(value));
    return sizeof(value);
}

static unsigned char *read_file(const char *path, size_t *length) {
    struct stat s;
    CHECK(!stat(path, &s) && s.st_size > 0 && s.st_size < (1 << 28));
    *length = s.st_size;
    unsigned char *p = malloc(*length);
    FILE *f = fopen(path, "rb");
    CHECK(p && f && fread(p, 1, *length, f) == *length && !fclose(f));
    return p;
}

static uint64_t now(void) {
    struct timespec ts;
    CHECK(!clock_gettime(CLOCK_MONOTONIC_RAW, &ts));
    return (uint64_t)ts.tv_sec * 1000000000 + ts.tv_nsec;
}

static size_t batch(unsigned count, uint64_t *elapsed) {
    size_t n = 0;
    uint64_t start = now();
    for (unsigned i = 0; i < count; i++)
        n = operation();
    *elapsed = now() - start;
    if (writing && operation == gzip_io) {
        off_t end = lseek(fd, 0, SEEK_END);
        CHECK(end > 0 && (size_t)end <= capacity);
        CHECK(pread(fd, output, end, 0) == end);
        n = end;
    }
    if (expected)
        CHECK(n == expected_len && !memcmp(output, expected, n));
    return n;
}

// The kernel's mm high water mark excludes the parent Python process before exec.
static long peak_kib(void) {
    FILE *status = fopen("/proc/self/status", "r");
    CHECK(status);
    char line[256];
    long rss = 0;
    while (fgets(line, sizeof(line), status))
        if (sscanf(line, "VmHWM: %ld kB", &rss) == 1)
            break;
    fclose(status);
    CHECK(rss > 0);
    return rss;
}

int main(int argc, char **argv) {
    CHECK(argc == 6 || (argc == 7 && !strcmp(argv[6], "prepare")));
    CHECK(!stat(argv[1], &identity));
    library = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!library)
        fprintf(stderr, "%s\n", dlerror());
    CHECK(library);
    const char *op = argv[2];
    level = atoi(argv[3]);
    if (strcmp(op, "inflate-init") && strcmp(op, "deflate-init"))
        input = read_file(argv[4], &input_len);
    if (argc == 6)
        expected = read_file(argv[5], &expected_len);
    capacity = input_len + expected_len + 2 * CHUNK;
    output = malloc(capacity);
    CHECK(output);
    if (!strcmp(op, "deflate-init")) {
        operation = encoder_lifecycle;
        LOAD(deflateInit2_);
        LOAD(deflateResetKeep);
        LOAD(deflateReset);
        LOAD(deflateEnd);
        LOAD(deflateSetHeader);
        LOAD(deflateTune);
        LOAD(deflatePending);
        LOAD(deflateUsed);
        LOAD(deflateBound);
        LOAD(deflateBound_z);
        LOAD(compressBound);
        LOAD(compressBound_z);
    } else if (!strcmp(op, "inflate-init")) {
        operation = lifecycle;
        LOAD(inflateInit2_);
        LOAD(inflateReset);
        LOAD(inflateEnd);
    } else if (!strcmp(op, "inflate-sync")) {
        operation = synchronize;
        LOAD(inflateInit2_);
        LOAD(inflateSync);
        LOAD(inflateEnd);
        input = realloc(input, input_len + 4);
        CHECK(input);
        memcpy(input + input_len, "\0\0\xff\xff", 4);
        input_len += 4;
    } else if (!strcmp(op, "deflate-params")) {
        operation = params;
        LOAD(deflateInit2_);
        LOAD(deflatePrime);
        LOAD(deflateParams);
        LOAD(deflate);
        LOAD(deflateEnd);
    } else if (!strcmp(op, "deflate-dict")) {
        operation = encoder_dictionary;
        LOAD(deflateInit2_);
        LOAD(deflateSetDictionary);
        LOAD(deflateGetDictionary);
        LOAD(deflateCopy);
        LOAD(deflateEnd);
    } else if (!strcmp(op, "inflate-dict")) {
        operation = dictionary;
        LOAD(inflateInit2_);
        LOAD(inflateSetDictionary);
        LOAD(inflateCopy);
        LOAD(inflateGetDictionary);
        LOAD(inflateEnd);
    } else if (!strcmp(op, "compress")) {
        operation = encode_once;
        LOAD(compress);
        LOAD(compress2);
        LOAD(compress_z);
        LOAD(compress2_z);
    } else if (!strcmp(op, "uncompress")) {
        operation = one_shot;
        LOAD(uncompress);
        LOAD(uncompress2);
        LOAD(uncompress_z);
        LOAD(uncompress2_z);
    } else if (!strcmp(op, "inflate-back")) {
        operation = callback_stream;
        LOAD(inflateBackInit_);
        LOAD(inflateBack);
        LOAD(inflateBackEnd);
    } else if (!strcmp(op, "deflate") || !strcmp(op, "inflate") ||
               !strcmp(op, "deflate-raw")) {
        operation = stream;
        raw = !strcmp(op, "deflate-raw");
        writing = raw || !strcmp(op, "deflate");
        if (writing) {
            LOAD(deflateInit2_);
            LOAD(deflate);
            LOAD(deflateEnd);
        } else {
            LOAD(inflateInit2_);
            LOAD(inflate);
            LOAD(inflateEnd);
        }
    } else if (!strcmp(op, "gzwrite") || !strcmp(op, "gzread")) {
        operation = gzip_io;
        writing = !strcmp(op, "gzwrite");
        LOAD(gzdopen);
        LOAD(gzbuffer);
        LOAD(gzclose);
        if (writing)
            LOAD(gzwrite);
        else
            LOAD(gzread);
        fd = memfd_create("gzip", MFD_CLOEXEC);
        CHECK(fd >= 0);
        if (!writing)
            CHECK(write(fd, input, input_len) == (ssize_t)input_len);
    } else {
        CHECK(!strcmp(op, "adler32") || !strcmp(op, "crc32"));
        operation = sum;
        checksum = resolve(op);
    }
    uint64_t elapsed;
    if (!expected) {
        size_t n = batch(1, &elapsed);
        FILE *f = fopen(argv[5], "wb");
        CHECK(f && fwrite(output, 1, n, f) == n && !fclose(f));
        return 0;
    }
    unsigned count;
    while (scanf("%u", &count) == 1 && count) {
        batch(count, &elapsed);
        printf("%llu\n", (unsigned long long)elapsed);
        fflush(stdout);
    }
    long rss = peak_kib();
    if (operation == stream || operation == callback_stream || operation == lifecycle ||
        operation == encoder_lifecycle || operation == encoder_dictionary || operation == params ||
        operation == dictionary || operation == synchronize) {
        tracking = 1;
        batch(1, &elapsed);
        CHECK(!live);
    }
    printf("%ld %zu\n", rss, peak);
    return 0;
}
