/*
 * String to integer conversions. No errno exists: a value out of range
 * gives the limit of the type in its direction, as the C standard has it,
 * without setting anything else.
 */

#include "libc.h"

#include <limits.h>
#include <stdlib.h>

/* The magnitude and sign of the number at s, and where it ends. */
typedef struct {
    unsigned long long magnitude;
    int negative;
    /* The magnitude exceeds unsigned long long. */
    int overflow;
    const char *end;
} libc_number;

static int is_space(char c)
{
    return c == ' ' || (c >= '\t' && c <= '\r');
}

/* The value of c as a digit, or 36 when it is none. */
static unsigned int digit_value(char c)
{
    if (c >= '0' && c <= '9') {
        return (unsigned int)(c - '0');
    }
    if (c >= 'a' && c <= 'z') {
        return (unsigned int)(c - 'a') + 10;
    }
    if (c >= 'A' && c <= 'Z') {
        return (unsigned int)(c - 'A') + 10;
    }
    return 36;
}

/*
 * Optional white space and sign, the prefix 0x or 0X of base 16 (base 0
 * picks 16 with it, 8 after another leading 0, otherwise 10), then
 * digits. Without a digit, or with a base other than 0 and 2 to 36, the
 * number ends at s: nothing is converted.
 */
static libc_number parse(const char *s, int base)
{
    libc_number number = {0, 0, 0, s};
    const char *p = s;

    if (base < 0 || base == 1 || base > 36) {
        return number;
    }
    while (is_space(*p)) {
        p++;
    }
    if (*p == '+' || *p == '-') {
        number.negative = *p == '-';
        p++;
    }
    if ((base == 0 || base == 16) && p[0] == '0' && (p[1] == 'x' || p[1] == 'X')
        && digit_value(p[2]) < 16) {
        p += 2;
        base = 16;
    } else if (base == 0) {
        base = *p == '0' ? 8 : 10;
    }

    unsigned long long limit = ULLONG_MAX / (unsigned int)base;
    const char *digits = p;
    for (unsigned int digit; (digit = digit_value(*p)) < (unsigned int)base; p++) {
        if (number.magnitude > limit
            || number.magnitude * (unsigned int)base > ULLONG_MAX - digit) {
            number.overflow = 1;
        } else {
            number.magnitude = number.magnitude * (unsigned int)base + digit;
        }
    }
    if (p != digits) {
        number.end = p;
    } else {
        number.negative = 0;
    }
    return number;
}

static void set_end(char **end, const libc_number *number)
{
    if (end != NULL) {
        *end = (char *)number->end;
    }
}

/* The signed value of number within [-max - 1, max]. */
static long long clamp_signed(const libc_number *number, long long max)
{
    unsigned long long umax = (unsigned long long)max;

    if (number->negative) {
        if (number->overflow || number->magnitude > umax + 1) {
            return -max - 1;
        }
        return number->magnitude == umax + 1 ? -max - 1 : -(long long)number->magnitude;
    }
    if (number->overflow || number->magnitude > umax) {
        return max;
    }
    return (long long)number->magnitude;
}

/* The unsigned value of number, negated in the type when it has a minus sign. */
static unsigned long long clamp_unsigned(const libc_number *number, unsigned long long max)
{
    if (number->overflow || number->magnitude > max) {
        return max;
    }
    return number->negative ? (0 - number->magnitude) & max : number->magnitude;
}

LIBC_WEAK long strtol(const char *restrict s, char **restrict end, int base)
{
    libc_number number = parse(s, base);
    set_end(end, &number);
    return (long)clamp_signed(&number, LONG_MAX);
}

LIBC_WEAK long long strtoll(const char *restrict s, char **restrict end, int base)
{
    libc_number number = parse(s, base);
    set_end(end, &number);
    return clamp_signed(&number, LLONG_MAX);
}

LIBC_WEAK unsigned long strtoul(const char *restrict s, char **restrict end, int base)
{
    libc_number number = parse(s, base);
    set_end(end, &number);
    return (unsigned long)clamp_unsigned(&number, ULONG_MAX);
}

LIBC_WEAK unsigned long long strtoull(const char *restrict s, char **restrict end, int base)
{
    libc_number number = parse(s, base);
    set_end(end, &number);
    return clamp_unsigned(&number, ULLONG_MAX);
}

LIBC_WEAK int atoi(const char *s)
{
    libc_number number = parse(s, 10);
    return (int)clamp_signed(&number, INT_MAX);
}

LIBC_WEAK long atol(const char *s)
{
    return strtol(s, NULL, 10);
}

LIBC_WEAK long long atoll(const char *s)
{
    return strtoll(s, NULL, 10);
}
