/* The Linux test driver is linked by filename, but at runtime the loader
 * resolves a SONAME. Reject fallback to system libz and interposition. */
#ifndef VERIFY_LOADED_H
#define VERIFY_LOADED_H
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/stat.h>

static void verify_loaded(const char *symbol, const void *function) {
    Dl_info info;
    struct stat expected, actual;
    if (!dladdr(function, &info) ||
        stat(info.dli_fname, &actual) || stat(EXPECT_ZLIB, &expected) ||
        actual.st_dev != expected.st_dev || actual.st_ino != expected.st_ino) {
        fprintf(stderr, "Expected %s from %s\n", symbol, EXPECT_ZLIB);
        exit(1);
    }
}
#define VERIFY_LOADED(name) verify_loaded(#name, (const void *)name)
#endif
