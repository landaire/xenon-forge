#include "libc.h"

#include <string.h>

/* One bit per byte value of the characters of set, the terminator included. */
typedef struct {
    uint32_t bits[256 / 32];
} libc_byte_set;

static void make_set(libc_byte_set *set, const char *chars)
{
    for (unsigned int i = 0; i < 256 / 32; i++) {
        set->bits[i] = 0;
    }
    set->bits[0] = 1;
    for (const unsigned char *p = (const unsigned char *)chars; *p != '\0'; p++) {
        set->bits[*p / 32] |= 1u << (*p % 32);
    }
}

static int in_set(const libc_byte_set *set, unsigned char byte)
{
    return (set->bits[byte / 32] >> (byte % 32)) & 1;
}

LIBC_WEAK size_t strspn(const char *s, const char *accept)
{
    libc_byte_set set;
    size_t i = 0;

    make_set(&set, accept);
    while (s[i] != '\0' && in_set(&set, (unsigned char)s[i])) {
        i++;
    }
    return i;
}

LIBC_WEAK size_t strcspn(const char *s, const char *reject)
{
    libc_byte_set set;
    size_t i = 0;

    make_set(&set, reject);
    while (!in_set(&set, (unsigned char)s[i])) {
        i++;
    }
    return i;
}

LIBC_WEAK char *strpbrk(const char *s, const char *accept)
{
    s += strcspn(s, accept);
    return *s != '\0' ? (char *)s : NULL;
}
