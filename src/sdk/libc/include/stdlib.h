/*
 * The part of <stdlib.h> that the console C library (src/sdk/libc) has.
 * Only the functions below exist.
 */

#ifndef XBOX360_LIBC_STDLIB_H
#define XBOX360_LIBC_STDLIB_H

#define __need_size_t
#define __need_NULL
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#define XBOX360_LIBC_RESTRICT
#else
#define XBOX360_LIBC_RESTRICT restrict
#endif

/*
 * The kernel pool of the calling thread's process (ExAllocatePoolWithTag,
 * tag 'libc'): the title pool on title threads, which the title's memory
 * holds and which the kernel resets when the title ends, the system pool
 * on system threads. Blocks are 8-byte aligned. malloc(0) and realloc(p, 0)
 * give a block of at least one byte.
 */
void *malloc(size_t size);
void *calloc(size_t count, size_t size);
void *realloc(void *block, size_t size);
void free(void *block);

int abs(int value);
long labs(long value);
long long llabs(long long value);

/* No errno exists: out of range values give the limit of the type. */
long strtol(const char *XBOX360_LIBC_RESTRICT s, char **XBOX360_LIBC_RESTRICT end, int base);
long long strtoll(const char *XBOX360_LIBC_RESTRICT s, char **XBOX360_LIBC_RESTRICT end, int base);
unsigned long strtoul(const char *XBOX360_LIBC_RESTRICT s, char **XBOX360_LIBC_RESTRICT end, int base);
unsigned long long strtoull(const char *XBOX360_LIBC_RESTRICT s, char **XBOX360_LIBC_RESTRICT end,
                            int base);
int atoi(const char *s);
long atol(const char *s);
long long atoll(const char *s);

/* Heapsort: not stable. */
void qsort(void *base, size_t count, size_t size, int (*compare)(const void *, const void *));
void *bsearch(const void *key, const void *base, size_t count, size_t size,
              int (*compare)(const void *, const void *));

#undef XBOX360_LIBC_RESTRICT
#ifdef __cplusplus
}
#endif

#endif
