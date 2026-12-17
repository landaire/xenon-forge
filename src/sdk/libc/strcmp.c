#include "libc.h"

#include <string.h>

/* Characters compare as unsigned char. */
LIBC_WEAK int strcmp(const char *a, const char *b)
{
    const unsigned char *p = (const unsigned char *)a;
    const unsigned char *q = (const unsigned char *)b;

    while (*p != '\0' && *p == *q) {
        p++;
        q++;
    }
    return *p - *q;
}

LIBC_WEAK int strncmp(const char *a, const char *b, size_t n)
{
    const unsigned char *p = (const unsigned char *)a;
    const unsigned char *q = (const unsigned char *)b;

    for (; n; n--, p++, q++) {
        if (*p != *q) {
            return *p - *q;
        }
        if (*p == '\0') {
            break;
        }
    }
    return 0;
}
