#include "libc.h"

#include <string.h>

/*
 * Bytes up to a word boundary, then a word at a time until a word has a
 * zero byte: (w - 0x01..01) & ~w & 0x80..80 is nonzero exactly then. An
 * aligned word never crosses a page, so reading the bytes after the
 * terminator in its word is safe.
 */
LIBC_WEAK size_t strlen(const char *s)
{
    const char *p = s;

    while ((uintptr_t)p & LIBC_WORD_MASK) {
        if (*p == '\0') {
            return (size_t)(p - s);
        }
        p++;
    }

    const libc_word *w = (const libc_word *)p;
    while (((*w - LIBC_WORD_ONES) & ~*w & LIBC_WORD_HIGHS) == 0) {
        w++;
    }

    p = (const char *)w;
    while (*p != '\0') {
        p++;
    }
    return (size_t)(p - s);
}

LIBC_WEAK size_t strnlen(const char *s, size_t n)
{
    size_t length = 0;

    while (length < n && s[length] != '\0') {
        length++;
    }
    return length;
}
