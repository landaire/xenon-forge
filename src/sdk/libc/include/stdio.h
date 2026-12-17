/*
 * The formatting functions of <stdio.h> that the console C library
 * (src/sdk/libc) has; no streams exist. The kernel's formatter does the
 * conversions (libc/vsnprintf.c lists them): d i o u x X with hh h l ll j
 * z t, c s p, e E f g G, n and %%. Others make the result -1.
 */

#ifndef XBOX360_LIBC_STDIO_H
#define XBOX360_LIBC_STDIO_H

#define __need_size_t
#define __need_NULL
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#define XBOX360_LIBC_RESTRICT
#else
#define XBOX360_LIBC_RESTRICT restrict
#endif

int snprintf(char *XBOX360_LIBC_RESTRICT s, size_t n, const char *XBOX360_LIBC_RESTRICT format, ...)
    __attribute__((format(printf, 3, 4)));
int vsnprintf(char *XBOX360_LIBC_RESTRICT s, size_t n, const char *XBOX360_LIBC_RESTRICT format,
              __builtin_va_list ap) __attribute__((format(printf, 3, 0)));

#undef XBOX360_LIBC_RESTRICT
#ifdef __cplusplus
}
#endif

#endif
