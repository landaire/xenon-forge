#include "libc.h"

#include <string.h>

/*
 * Word at a time when d and s have the same offset in a word, otherwise a
 * byte at a time: no access is unaligned, which uncached and write-combined
 * memory requires. Each block of four words is loaded before it is stored,
 * so the copy is also correct for an overlap with d below s (memmove).
 */
LIBC_HIDDEN void __libc_copy_forward(unsigned char *d, const unsigned char *s, size_t n)
{
    if (n >= 2 * LIBC_WORD_SIZE && LIBC_CO_ALIGNED(d, s)) {
        while ((uintptr_t)d & LIBC_WORD_MASK) {
            *d++ = *s++;
            n--;
        }

        libc_word *dw = (libc_word *)d;
        const libc_word *sw = (const libc_word *)s;
        for (; n >= 4 * LIBC_WORD_SIZE; n -= 4 * LIBC_WORD_SIZE) {
            libc_word w0 = sw[0];
            libc_word w1 = sw[1];
            libc_word w2 = sw[2];
            libc_word w3 = sw[3];
            dw[0] = w0;
            dw[1] = w1;
            dw[2] = w2;
            dw[3] = w3;
            sw += 4;
            dw += 4;
        }
        for (; n >= LIBC_WORD_SIZE; n -= LIBC_WORD_SIZE) {
            *dw++ = *sw++;
        }
        d = (unsigned char *)dw;
        s = (const unsigned char *)sw;
    }

    while (n--) {
        *d++ = *s++;
    }
}

LIBC_WEAK void *memcpy(void *restrict dest, const void *restrict src, size_t n)
{
    __libc_copy_forward(dest, src, n);
    return dest;
}
