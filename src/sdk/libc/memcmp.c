#include "libc.h"

#include <string.h>

/* Skips equal words when a and b have the same offset in a word; the bytes decide. */
LIBC_WEAK int memcmp(const void *a, const void *b, size_t n)
{
    const unsigned char *p = a;
    const unsigned char *q = b;

    if (n >= 2 * LIBC_WORD_SIZE && LIBC_CO_ALIGNED(p, q)) {
        while ((uintptr_t)p & LIBC_WORD_MASK) {
            if (*p != *q) {
                return *p - *q;
            }
            p++;
            q++;
            n--;
        }
        while (n >= LIBC_WORD_SIZE && *(const libc_word *)p == *(const libc_word *)q) {
            p += LIBC_WORD_SIZE;
            q += LIBC_WORD_SIZE;
            n -= LIBC_WORD_SIZE;
        }
    }

    for (; n; n--, p++, q++) {
        if (*p != *q) {
            return *p - *q;
        }
    }
    return 0;
}

LIBC_WEAK void *memchr(const void *s, int c, size_t n)
{
    const unsigned char *p = s;
    unsigned char byte = (unsigned char)c;

    for (; n; n--, p++) {
        if (*p == byte) {
            return (void *)p;
        }
    }
    return NULL;
}
