#include "libc.h"

#include <stdlib.h>

typedef int (*libc_compare)(const void *, const void *);

static void swap(unsigned char *a, unsigned char *b, size_t size)
{
    while (size--) {
        unsigned char t = *a;
        *a++ = *b;
        *b++ = t;
    }
}

/* Moves the element at root down the max-heap of count elements of base. */
static void sift_down(unsigned char *base, size_t root, size_t count, size_t size, libc_compare compare)
{
    for (;;) {
        size_t child = 2 * root + 1;
        if (child >= count) {
            return;
        }
        if (child + 1 < count && compare(base + child * size, base + (child + 1) * size) < 0) {
            child++;
        }
        if (compare(base + root * size, base + child * size) >= 0) {
            return;
        }
        swap(base + root * size, base + child * size, size);
        root = child;
    }
}

/*
 * Heapsort: O(n log n) comparisons in the worst case, no recursion and no
 * memory beyond the array. Not stable, as the C standard allows.
 */
LIBC_WEAK void qsort(void *base, size_t count, size_t size, libc_compare compare)
{
    unsigned char *bytes = base;

    if (count < 2 || size == 0) {
        return;
    }
    for (size_t root = count / 2; root-- > 0;) {
        sift_down(bytes, root, count, size, compare);
    }
    for (size_t end = count - 1; end > 0; end--) {
        swap(bytes, bytes + end * size, size);
        sift_down(bytes, 0, end, size, compare);
    }
}

/* Binary search of the sorted array; any of several equal elements may be found. */
LIBC_WEAK void *bsearch(const void *key, const void *base, size_t count, size_t size, libc_compare compare)
{
    const unsigned char *bytes = base;

    while (count > 0) {
        const unsigned char *middle = bytes + (count / 2) * size;
        int order = compare(key, middle);
        if (order == 0) {
            return (void *)middle;
        }
        if (order > 0) {
            bytes = middle + size;
            count -= count / 2 + 1;
        } else {
            count /= 2;
        }
    }
    return NULL;
}
