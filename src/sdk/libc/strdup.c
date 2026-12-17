#include "libc.h"

#include <stdlib.h>
#include <string.h>

/* Copies from malloc; NULL when it fails. */
LIBC_WEAK char *strdup(const char *s)
{
    size_t size = strlen(s) + 1;
    char *copy = malloc(size);

    if (copy != NULL) {
        memcpy(copy, s, size);
    }
    return copy;
}

/* At most n characters of s, always terminated. */
LIBC_WEAK char *strndup(const char *s, size_t n)
{
    size_t length = strnlen(s, n);
    char *copy = malloc(length + 1);

    if (copy != NULL) {
        memcpy(copy, s, length);
        copy[length] = '\0';
    }
    return copy;
}
