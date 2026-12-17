#include "libc.h"

#include <string.h>

/*
 * Copies forward unless dest starts inside the source, then backward:
 * either way every byte of the source is read before it is overwritten.
 */
LIBC_WEAK void *memmove(void *dest, const void *src, size_t n)
{
    unsigned char *d = dest;
    const unsigned char *s = src;

    if (d == s) {
        return dest;
    }
    /* d below s, or at or past the end of the source. */
    if ((uintptr_t)d - (uintptr_t)s >= n) {
        __libc_copy_forward(d, s, n);
        return dest;
    }

    d += n;
    s += n;
    if (n >= 2 * LIBC_WORD_SIZE && LIBC_CO_ALIGNED(d, s)) {
        while ((uintptr_t)d & LIBC_WORD_MASK) {
            *--d = *--s;
            n--;
        }

        libc_word *dw = (libc_word *)d;
        const libc_word *sw = (const libc_word *)s;
        for (; n >= 4 * LIBC_WORD_SIZE; n -= 4 * LIBC_WORD_SIZE) {
            sw -= 4;
            dw -= 4;
            libc_word w3 = sw[3];
            libc_word w2 = sw[2];
            libc_word w1 = sw[1];
            libc_word w0 = sw[0];
            dw[3] = w3;
            dw[2] = w2;
            dw[1] = w1;
            dw[0] = w0;
        }
        for (; n >= LIBC_WORD_SIZE; n -= LIBC_WORD_SIZE) {
            *--dw = *--sw;
        }
        d = (unsigned char *)dw;
        s = (const unsigned char *)sw;
    }

    while (n--) {
        *--d = *--s;
    }
    return dest;
}
