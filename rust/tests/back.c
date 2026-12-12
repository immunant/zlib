// Compare every callback and the fast decoder's public stream cursors.
#include "trace.h"
static Bytef data[65536], window[32768];
struct io {
    z_stream *stream;
    unsigned pos, len, chunk, writes, reject;
};

static void snapshot(struct io *io, const char *what, int rc) {
    z_stream *s = io->stream;
    trace(what, rc, s);
    printf("cursors %td %td\n", s->next_in ? s->next_in - data : -1,
           s->next_out ? s->next_out - window : -1);
}

static unsigned pull(void *opaque, z_const unsigned char **next) {
    struct io *io = opaque;
    unsigned n = io->len - io->pos;
    if (n > io->chunk) n = io->chunk;
    snapshot(io, "pull", n);
    *next = data + io->pos;
    io->pos += n;
    return n;
}

static int push(void *opaque, unsigned char *bytes, unsigned n) {
    struct io *io = opaque;
    assert(bytes == window && n && n <= sizeof(window));
    snapshot(io, "push", n);
    assert(fwrite(bytes, 1, n, stdout) == n);
    putchar('\n');
    return ++io->writes == io->reject;
}

static void run(int bits, unsigned len, unsigned chunk, unsigned fail,
                unsigned reject, int initial) {
    z_stream s = {0};
    struct counts c = {.stream=&s, .fail=fail};
    s.zalloc = allocate;
    s.zfree = release;
    s.opaque = &c;
    s.total_in = 123;
    s.total_out = 456;
    s.adler = 777;
    s.msg = "before";
    printf("case %d %u %u %u %u %d\n",bits,len,chunk,fail,reject,initial);
    CALL(inflateBackInit(&s,bits,window));
    if (!s.state) return;
    for (int call=0;call<2;call++) {
        struct io io = {.stream=&s,.len=len,.chunk=chunk,.reject=reject};
        s.next_in = NULL;
        s.avail_in = 11;
        if (initial || call) {
            s.next_in = data;
            s.avail_in = io.pos = call ? len : (chunk < len ? chunk : len);
        }
        int rc = inflateBack(&s,pull,&io,push,&io);
        snapshot(&io,"returned",rc);
    }
    CALL(inflateBackEnd(&s));
    for (unsigned i=0;i<8;i++) assert(!c.live[i]);
}

int main(void) {
    VERIFY_LOADED(inflateBackInit_);
    VERIFY_LOADED(inflateBack);
    VERIFY_LOADED(inflateBackEnd);
    z_stream s = {0};
    assert(inflateBackInit(NULL, 15, window) == Z_STREAM_ERROR);
    assert(inflateBack(NULL, NULL, NULL, NULL, NULL) == Z_STREAM_ERROR);
    assert(inflateBackEnd(NULL) == Z_STREAM_ERROR);
    CALL(inflateBackInit_(&s,15,window,NULL,sizeof(s)));
    CALL(inflateBackInit_(&s,15,window,ZLIB_VERSION,0));
    CALL(inflateBackInit(&s,15,NULL));
    CALL(inflateBackInit(&s,7,window));
    CALL(inflateBackInit(&s,16,window));
    CALL(inflateBack(&s,pull,NULL,push,NULL));
    CALL(inflateBackEnd(&s));
    CALL(inflateBackInit(&s,15,window));
    CALL(inflateBackEnd(&s));
    int args[7];
    while (fread(args,sizeof(args),1,stdin)) {
        unsigned len = args[1];
        assert(len <= sizeof(data));
        assert(fread(data,1,len,stdin) == len);
        if (args[0] >= 0) continue;
        run(-args[0],len,args[2],args[5],0,args[4]&1);
        if (args[3]==16400) {
            for (int bits=8;bits<=15;bits++) {
                run(bits,len,13,0,0,0);
                run(bits,len,4096,0,1,1);
                run(bits,len,4096,0,3,0);
            }
        }
    }
    assert(feof(stdin));
}
