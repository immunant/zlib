// Use the original test program, omitting file I/O until gz* is staged.
#define _GNU_SOURCE
#define NO_GZCOMPRESS
#define main example_main
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wunused-parameter"
#include "test/example.c"
#pragma GCC diagnostic pop
#undef main
#define EXPECT_ZLIB getenv("TEST_LIBRARY")
#include "verify-loaded.h"

int main(int argc, char **argv) {
    VERIFY_LOADED(compress);
    VERIFY_LOADED(uncompress);
    VERIFY_LOADED(deflate);
    VERIFY_LOADED(inflate);
    return example_main(argc, argv);
}
