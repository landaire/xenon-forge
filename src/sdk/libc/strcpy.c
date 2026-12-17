#include "libc.h"

#include <string.h>

LIBC_WEAK char *strcpy(char *restrict dest, const char *restrict src)
{
    char *d = dest;

    while ((*d++ = *src++) != '\0') {
    }
    return dest;
}

/* Pads with null bytes to n; leaves dest unterminated when src has n or more characters. */
LIBC_WEAK char *strncpy(char *restrict dest, const char *restrict src, size_t n)
{
    size_t i = 0;

    for (; i < n && src[i] != '\0'; i++) {
        dest[i] = src[i];
    }
    for (; i < n; i++) {
        dest[i] = '\0';
    }
    return dest;
}

LIBC_WEAK char *strcat(char *restrict dest, const char *restrict src)
{
    strcpy(dest + strlen(dest), src);
    return dest;
}

/* Appends at most n characters of src, then a null byte. */
LIBC_WEAK char *strncat(char *restrict dest, const char *restrict src, size_t n)
{
    char *d = dest + strlen(dest);

    for (; n && *src != '\0'; n--) {
        *d++ = *src++;
    }
    *d = '\0';
    return dest;
}
