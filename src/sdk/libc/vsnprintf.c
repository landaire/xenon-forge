/*
 * snprintf and vsnprintf with the C standard's results, formatted by the
 * kernel's _vsnprintf one conversion at a time.
 *
 * The kernel formats the Microsoft way: its va_list is an array of 8-byte
 * slots, it reads 64-bit integers only with the size prefix I64, and it
 * knows neither hh, ll, j, z nor t. This file reads each argument with the
 * caller's va_list, which on PPC32 code is the SysV structure, converts it,
 * and passes the kernel one conversion with its argument in a slot: integers
 * as I64 conversions of their converted value, other arguments in the low
 * word or as a double. Text between conversions, the count of characters
 * and truncation are this file's: the result is the length of the whole
 * output, the buffer always ends with a null byte when n > 0, and %n stores
 * the count so far.
 *
 * Conversions: d i o u x X with the lengths hh h l ll j z t; c s p without
 * a length (no wide characters); e E f g G, also with l and L (long double
 * converts to double); n; %%. Flags, field width and precision as the C
 * standard, * included. A conversion it does not know (a A F, wide
 * characters, L with an integer) makes the result -1.
 */

#include "libc.h"

#include <limits.h>
#include <stdarg.h>
#include <stdio.h>

/* An argument as the kernel's va_list holds it. */
typedef union {
    unsigned long long integer;
    double real;
} libc_slot;

enum {
    FLAG_LEFT = 1,
    FLAG_PLUS = 2,
    FLAG_SPACE = 4,
    FLAG_ALTERNATE = 8,
    FLAG_ZERO = 16,
};

enum libc_length {
    LENGTH_NONE,
    LENGTH_HH,
    LENGTH_H,
    LENGTH_L,
    LENGTH_LL,
    LENGTH_J,
    LENGTH_Z,
    LENGTH_T,
    LENGTH_LONG_DOUBLE,
};

/* The output so far: characters past n - 1 are counted, not stored. */
typedef struct {
    char *buffer;
    size_t size;
    size_t count;
} libc_output;

/* Room for the next characters before the null byte. */
static size_t room(const libc_output *out)
{
    return out->size > 0 && out->count < out->size - 1 ? out->size - 1 - out->count : 0;
}

static void put_text(libc_output *out, const char *text, size_t length)
{
    size_t stored = room(out);

    if (stored > length) {
        stored = length;
    }
    for (size_t i = 0; i < stored; i++) {
        out->buffer[out->count + i] = text[i];
    }
    out->count += length;
}

/*
 * The kernel's _vsnprintf stores what fits and returns -1 when the
 * conversion does not fit; _vscprintf then gives its length.
 */
static int put_conversion(libc_output *out, const char *spec, libc_slot *argument)
{
    size_t available = room(out);

    if (available > 0) {
        int written = _vsnprintf(out->buffer + out->count, available > INT_MAX ? INT_MAX : available,
                                 spec, argument);
        if (written >= 0) {
            out->count += (size_t)written;
            return 0;
        }
    }

    int length = _vscprintf(spec, argument);
    if (length < 0) {
        return -1;
    }
    out->count += (size_t)length;
    return 0;
}

/* A decimal field of the format; -1 when it exceeds INT_MAX. */
static int read_decimal(const char **format)
{
    const char *p = *format;
    int value = 0;

    for (; *p >= '0' && *p <= '9'; p++) {
        int digit = *p - '0';
        if (value > (INT_MAX - digit) / 10) {
            return -1;
        }
        value = value * 10 + digit;
    }
    *format = p;
    return value;
}

static char *put_decimal(char *p, int value)
{
    char digits[10];
    int count = 0;

    do {
        digits[count++] = (char)('0' + value % 10);
        value /= 10;
    } while (value > 0);
    while (count > 0) {
        *p++ = digits[--count];
    }
    return p;
}

static enum libc_length read_length(const char **format)
{
    const char *p = *format;
    enum libc_length length = LENGTH_NONE;

    switch (*p) {
    case 'h':
        length = p[1] == 'h' ? LENGTH_HH : LENGTH_H;
        p += length == LENGTH_HH ? 2 : 1;
        break;
    case 'l':
        length = p[1] == 'l' ? LENGTH_LL : LENGTH_L;
        p += length == LENGTH_LL ? 2 : 1;
        break;
    case 'j':
        length = LENGTH_J;
        p++;
        break;
    case 'z':
        length = LENGTH_Z;
        p++;
        break;
    case 't':
        length = LENGTH_T;
        p++;
        break;
    case 'L':
        length = LENGTH_LONG_DOUBLE;
        p++;
        break;
    default:
        break;
    }
    *format = p;
    return length;
}

/* A signed integer argument of length, sign-extended. */
static long long signed_argument(va_list *ap, enum libc_length length)
{
    switch (length) {
    case LENGTH_HH:
        return (signed char)va_arg(*ap, int);
    case LENGTH_H:
        return (short)va_arg(*ap, int);
    case LENGTH_L:
        return va_arg(*ap, long);
    case LENGTH_LL:
        return va_arg(*ap, long long);
    case LENGTH_J:
        return va_arg(*ap, intmax_t);
    case LENGTH_Z: {
        /* The signed type of size_t's width. */
        size_t value = va_arg(*ap, size_t);
        return value > (size_t)-1 / 2 ? -(long long)((size_t)-1 - value) - 1 : (long long)value;
    }
    case LENGTH_T:
        return va_arg(*ap, ptrdiff_t);
    default:
        return va_arg(*ap, int);
    }
}

/* An unsigned integer argument of length, zero-extended. */
static unsigned long long unsigned_argument(va_list *ap, enum libc_length length)
{
    switch (length) {
    case LENGTH_HH:
        return (unsigned char)va_arg(*ap, unsigned int);
    case LENGTH_H:
        return (unsigned short)va_arg(*ap, unsigned int);
    case LENGTH_L:
        return va_arg(*ap, unsigned long);
    case LENGTH_LL:
        return va_arg(*ap, unsigned long long);
    case LENGTH_J:
        return va_arg(*ap, uintmax_t);
    case LENGTH_Z:
        return va_arg(*ap, size_t);
    case LENGTH_T:
        /* The unsigned type of ptrdiff_t's width, which is size_t's. */
        return (size_t)va_arg(*ap, ptrdiff_t);
    default:
        return va_arg(*ap, unsigned int);
    }
}

static void store_count(va_list *ap, enum libc_length length, size_t count)
{
    switch (length) {
    case LENGTH_HH:
        *va_arg(*ap, signed char *) = (signed char)count;
        break;
    case LENGTH_H:
        *va_arg(*ap, short *) = (short)count;
        break;
    case LENGTH_L:
        *va_arg(*ap, long *) = (long)count;
        break;
    case LENGTH_LL:
        *va_arg(*ap, long long *) = (long long)count;
        break;
    case LENGTH_J:
        *va_arg(*ap, intmax_t *) = (intmax_t)count;
        break;
    case LENGTH_Z:
        *va_arg(*ap, size_t *) = count;
        break;
    case LENGTH_T:
        *va_arg(*ap, ptrdiff_t *) = (ptrdiff_t)count;
        break;
    default:
        *va_arg(*ap, int *) = (int)count;
        break;
    }
}

/*
 * The conversion at format, after its '%': reads its arguments, formats it
 * into out and returns the format after it, or NULL for a conversion this
 * library does not support.
 */
static const char *convert(libc_output *out, const char *format, va_list *ap)
{
    unsigned int flags = 0;
    int width = -1;
    int precision = -1;

    for (;; format++) {
        if (*format == '-') {
            flags |= FLAG_LEFT;
        } else if (*format == '+') {
            flags |= FLAG_PLUS;
        } else if (*format == ' ') {
            flags |= FLAG_SPACE;
        } else if (*format == '#') {
            flags |= FLAG_ALTERNATE;
        } else if (*format == '0') {
            flags |= FLAG_ZERO;
        } else {
            break;
        }
    }

    if (*format == '*') {
        format++;
        int value = va_arg(*ap, int);
        if (value < 0) {
            /* A negative width is the '-' flag and its magnitude. */
            if (value == INT_MIN) {
                return NULL;
            }
            flags |= FLAG_LEFT;
            value = -value;
        }
        width = value;
    } else if (*format >= '1' && *format <= '9') {
        width = read_decimal(&format);
        if (width < 0) {
            return NULL;
        }
    }

    if (*format == '.') {
        format++;
        if (*format == '*') {
            format++;
            /* A negative precision is as if it were omitted. */
            int value = va_arg(*ap, int);
            precision = value < 0 ? -1 : value;
        } else {
            precision = read_decimal(&format);
            if (precision < 0) {
                return NULL;
            }
        }
    }

    enum libc_length length = read_length(&format);
    char conversion = *format++;

    /* '-' overrides '0', and '+' overrides ' '. */
    if (flags & FLAG_LEFT) {
        flags &= ~FLAG_ZERO;
    }
    if (flags & FLAG_PLUS) {
        flags &= ~FLAG_SPACE;
    }

    libc_slot argument;
    int is_integer = 0;
    switch (conversion) {
    case 'd':
    case 'i':
        if (length == LENGTH_LONG_DOUBLE) {
            return NULL;
        }
        argument.integer = (unsigned long long)signed_argument(ap, length);
        is_integer = 1;
        break;
    case 'o':
    case 'u':
    case 'x':
    case 'X':
        if (length == LENGTH_LONG_DOUBLE) {
            return NULL;
        }
        argument.integer = unsigned_argument(ap, length);
        is_integer = 1;
        break;
    case 'c':
        if (length != LENGTH_NONE) {
            return NULL;
        }
        argument.integer = (unsigned char)va_arg(*ap, int);
        break;
    case 's':
        if (length != LENGTH_NONE) {
            return NULL;
        }
        argument.integer = (uintptr_t)va_arg(*ap, const char *);
        break;
    case 'p':
        if (length != LENGTH_NONE) {
            return NULL;
        }
        argument.integer = (uintptr_t)va_arg(*ap, void *);
        break;
    case 'e':
    case 'E':
    case 'f':
    case 'g':
    case 'G':
        if (length == LENGTH_LONG_DOUBLE) {
            argument.real = (double)va_arg(*ap, long double);
        } else if (length == LENGTH_NONE || length == LENGTH_L) {
            argument.real = va_arg(*ap, double);
        } else {
            return NULL;
        }
        break;
    case 'n':
        store_count(ap, length, out->count);
        return format;
    default:
        return NULL;
    }

    /* "%" flags width .precision I64 conversion: at most 34 characters. */
    char spec[40];
    char *p = spec;
    *p++ = '%';
    if (flags & FLAG_LEFT) {
        *p++ = '-';
    }
    if (flags & FLAG_PLUS) {
        *p++ = '+';
    }
    if (flags & FLAG_SPACE) {
        *p++ = ' ';
    }
    if (flags & FLAG_ALTERNATE) {
        *p++ = '#';
    }
    if (flags & FLAG_ZERO) {
        *p++ = '0';
    }
    if (width >= 0) {
        p = put_decimal(p, width);
    }
    if (precision >= 0) {
        *p++ = '.';
        p = put_decimal(p, precision);
    }
    if (is_integer) {
        *p++ = 'I';
        *p++ = '6';
        *p++ = '4';
    }
    *p++ = conversion;
    *p = '\0';

    return put_conversion(out, spec, &argument) == 0 ? format : NULL;
}

LIBC_WEAK int vsnprintf(char *restrict s, size_t n, const char *restrict format, va_list ap)
{
    libc_output out = {s, n, 0};
    int failed = 0;
    va_list arguments;

    va_copy(arguments, ap);
    while (*format != '\0') {
        const char *text = format;
        while (*format != '\0' && *format != '%') {
            format++;
        }
        put_text(&out, text, (size_t)(format - text));
        if (*format == '\0') {
            break;
        }

        format++;
        if (*format == '%') {
            put_text(&out, "%", 1);
            format++;
            continue;
        }
        format = convert(&out, format, &arguments);
        if (format == NULL) {
            failed = 1;
            break;
        }
    }
    va_end(arguments);

    if (n > 0) {
        s[out.count < n - 1 ? out.count : n - 1] = '\0';
    }
    return failed || out.count > INT_MAX ? -1 : (int)out.count;
}

LIBC_WEAK int snprintf(char *restrict s, size_t n, const char *restrict format, ...)
{
    va_list ap;

    va_start(ap, format);
    int result = vsnprintf(s, n, format, ap);
    va_end(ap);
    return result;
}
