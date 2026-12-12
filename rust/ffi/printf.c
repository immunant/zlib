/* Only the native C compiler handles ... and the platform's va_list. */
#include <stdarg.h>
#include <stdio.h>
#include "../../zlib.h"

extern int rust_format_begin(gzFile, char **);
extern int rust_format_end(gzFile, int);

static int format_args(gzFile file, const char *format, va_list args) {
    char *dest;
    int capacity = rust_format_begin(file, &dest);
    if (capacity <= 0)
        return capacity;
    return rust_format_end(file, vsnprintf(dest, (size_t)capacity, format, args));
}

int ZEXPORTVA gzvprintf(gzFile file, const char *format, va_list args) {
    return format_args(file, format, args);
}

int ZEXPORTVA gzprintf(gzFile file, const char *format, ...) {
    va_list args;
    va_start(args, format);
    int len = format_args(file, format, args);
    va_end(args);
    return len;
}
