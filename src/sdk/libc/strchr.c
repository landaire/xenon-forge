#include "libc.h"

#include <string.h>

/* The terminator is part of the string: strchr(s, '\0') finds it. */
LIBC_WEAK char *strchr(const char *s, int c)
{
    char ch = (char)c;

    for (;; s++) {
        if (*s == ch) {
            return (char *)s;
        }
        if (*s == '\0') {
            return NULL;
        }
    }
}

LIBC_WEAK char *strrchr(const char *s, int c)
{
    char ch = (char)c;
    const char *found = NULL;

    for (;; s++) {
        if (*s == ch) {
            found = s;
        }
        if (*s == '\0') {
            return (char *)found;
        }
    }
}

/* The first match by direct comparison at each position; an empty needle matches at once. */
LIBC_WEAK char *strstr(const char *haystack, const char *needle)
{
    if (*needle == '\0') {
        return (char *)haystack;
    }

    for (; *haystack != '\0'; haystack++) {
        const char *h = haystack;
        const char *n = needle;
        while (*n != '\0' && *h == *n) {
            h++;
            n++;
        }
        if (*n == '\0') {
            return (char *)haystack;
        }
    }
    return NULL;
}
