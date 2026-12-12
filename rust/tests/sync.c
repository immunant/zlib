// Exercise full-flush recovery after a corrupt block, including checksum
// suppression and the public state before and after each marker fragment.
#include "trace.h"

static void recover(int bits, unsigned chunk) {
    Bytef zlib[] = {0x78,0x9c};
    Bytef gzip[] = {31,139,8,0,0,0,0,0,0,3};
    Bytef corrupt[] = {0,1,0,254,255,'X',6};
    Bytef rest[] = {
        0,0,255,0,12,0,0,0,13,11,16,17,19,99,5,0,0,255,0,0,0,255,255,
        1,1,0,254,255,'Y',1,2,3,4,5,6,7,8
    };
    z_stream s = {0};
    struct counts c = {.stream=&s};
    s.zalloc = allocate;
    s.zfree = release;
    s.opaque = &c;
    CALL(inflateInit2(&s, bits));
    s.next_out = output;
    s.avail_out = sizeof(output);
    if (bits > 0) {
        s.next_in = bits == 15 ? zlib : gzip;
        s.avail_in = bits == 15 ? sizeof(zlib) : sizeof(gzip);
        CALL(inflate(&s, Z_NO_FLUSH));
    }
    s.next_in = corrupt;
    s.avail_in = sizeof(corrupt);
    CALL(inflate(&s, Z_NO_FLUSH));
    assert(s.msg && s.total_out == 1 && output[0] == 'X');
    CALL(inflateSync(&s));
    s.next_in = rest;
    for (;;) {
        unsigned remain = sizeof(rest) - (s.next_in - rest);
        assert(remain);
        s.avail_in = remain < chunk ? remain : chunk;
        int rc = inflateSync(&s);
        trace("sync", rc, &s);
        printf("offset %td\n", s.next_in - rest);
        if (rc == Z_OK) break;
        assert(rc == Z_DATA_ERROR && !s.avail_in);
        CALL(inflate(&s, Z_NO_FLUSH));
    }
    s.avail_in = sizeof(rest) - (s.next_in - rest);
    CALL(inflate(&s, Z_FINISH));
    assert(s.total_out == 2 && output[1] == 'Y');
    CALL(inflateEnd(&s));
    for (unsigned i=0; i<8; i++) assert(!c.live[i]);
}

static void primed(unsigned bytes, unsigned extra) {
    Bytef raw[] = {0,0,255,255,3,0};
    z_stream s = {0};
    CALL(inflateInit(&s));
    if (extra) CALL(inflatePrime(&s, extra, -1));
    for (unsigned i=0; i<bytes; i++) CALL(inflatePrime(&s, 8, raw[i]));
    CALL(inflateSync(&s));
    s.next_in = raw+bytes;
    s.avail_in = sizeof(raw)-bytes;
    if (bytes < 4) CALL(inflateSync(&s));
    s.next_out = output;
    s.avail_out = sizeof(output);
    int rc = inflate(&s, 0);
    trace("post-prime",rc,&s);
    assert(rc == Z_STREAM_END);
    CALL(inflateEnd(&s));
}

int main(void) {
    VERIFY_LOADED(inflateSync);
    assert(inflateSync(NULL) == Z_STREAM_ERROR);
    for (unsigned chunk=1; chunk<=32; chunk++) {
        recover(-15, chunk);
        recover(15, chunk);
        recover(31, chunk);
    }
    for (unsigned bytes=0;bytes<=4;bytes++)
        for (unsigned extra=0;extra<=7 && bytes*8+extra<=32;extra++)
            primed(bytes, extra);
}
