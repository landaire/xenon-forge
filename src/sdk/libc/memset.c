#include "libc.h"

#include <string.h>

/* Bytes up to a word boundary, then aligned words, then the remaining bytes. */
LIBC_WEAK void *memset(void *dest, int c, size_t n)
{
    unsigned char *d = dest;
    unsigned char byte = (unsigned char)c;

    if (n >= 2 * LIBC_WORD_SIZE) {
        while ((uintptr_t)d & LIBC_WORD_MASK) {
            *d++ = byte;
            n--;
        }

        libc_word word = LIBC_WORD_ONES * byte;
        libc_word *dw = (libc_word *)d;
        for (; n >= 4 * LIBC_WORD_SIZE; n -= 4 * LIBC_WORD_SIZE) {
            dw[0] = word;
            dw[1] = word;
            dw[2] = word;
            dw[3] = word;
            dw += 4;
        }
        for (; n >= LIBC_WORD_SIZE; n -= LIBC_WORD_SIZE) {
            *dw++ = word;
        }
        d = (unsigned char *)dw;
    }

    while (n--) {
        *d++ = byte;
    }
    return dest;
}
