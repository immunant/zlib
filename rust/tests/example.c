#define _GNU_SOURCE
#define main example_main
#include "test/example.c"
#undef main
#include <assert.h>
#include <unistd.h>
#define EXPECT_ZLIB getenv("TEST_LIBRARY")
#include "verify-loaded.h"

int main(int argc, char **argv) {
    VERIFY_LOADED(compress);
    VERIFY_LOADED(uncompress);
    VERIFY_LOADED(deflate);
    VERIFY_LOADED(inflate);
    VERIFY_LOADED(gzread);
    char tmp[] = "/tmp/example-XXXXXX";
    assert(mkdtemp(tmp) && !chdir(tmp));
    int rc = example_main(argc, argv);
    assert(!unlink("foo.gz") && !chdir("/") && !rmdir(tmp));
    return rc;
}
