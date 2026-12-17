/*
 * Host test of the console C library: the library's sources compiled for
 * the host under the names of rename.h, against byte-by-byte references.
 */

#include "rename.h"

#include <limits.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

int printf(const char *format, ...);

extern long kernel_live_blocks;

static int failures;

#define CHECK(condition)                                                      \
    do {                                                                      \
        if (!(condition)) {                                                   \
            printf("%s:%d: check failed: %s\n", __FILE__, __LINE__, #condition); \
            failures++;                                                       \
        }                                                                     \
    } while (0)

#define AREA 192

static unsigned char area[AREA];
static unsigned char expected[AREA];
static unsigned char scratch[AREA];

static void fill(unsigned char *bytes, unsigned int seed)
{
    for (int i = 0; i < AREA; i++) {
        bytes[i] = (unsigned char)(seed + i * 7 + (i >> 3));
    }
}

static int same(const unsigned char *a, const unsigned char *b, int n)
{
    for (int i = 0; i < n; i++) {
        if (a[i] != b[i]) {
            return 0;
        }
    }
    return 1;
}

/* Every offset of source and destination and every length up to 100, with the rest untouched. */
static void test_memcpy(void)
{
    for (int d = 0; d < 16; d++) {
        for (int s = 0; s < 16; s++) {
            for (int n = 0; n <= 100; n++) {
                fill(area, 1);
                fill(scratch, 99);
                for (int i = 0; i < AREA; i++) {
                    expected[i] = area[i];
                }
                for (int i = 0; i < n; i++) {
                    expected[32 + d + i] = scratch[s + i];
                }
                CHECK(memcpy(area + 32 + d, scratch + s, (size_t)n) == area + 32 + d);
                CHECK(same(area, expected, AREA));
            }
        }
    }
}

/* Overlaps in both directions at every distance, as a copy through a temporary would give. */
static void test_memmove(void)
{
    for (int d = 0; d < 40; d++) {
        for (int s = 0; s < 40; s++) {
            for (int n = 0; n <= 100; n++) {
                fill(area, 3);
                for (int i = 0; i < AREA; i++) {
                    expected[i] = area[i];
                }
                for (int i = 0; i < n; i++) {
                    scratch[i] = area[20 + s + i];
                }
                for (int i = 0; i < n; i++) {
                    expected[20 + d + i] = scratch[i];
                }
                CHECK(memmove(area + 20 + d, area + 20 + s, (size_t)n) == area + 20 + d);
                CHECK(same(area, expected, AREA));
            }
        }
    }
}

static void test_memset(void)
{
    for (int d = 0; d < 16; d++) {
        for (int n = 0; n <= 100; n++) {
            fill(area, 5);
            for (int i = 0; i < AREA; i++) {
                expected[i] = area[i];
            }
            for (int i = 0; i < n; i++) {
                expected[8 + d + i] = 0xA5;
            }
            /* Only the low byte of c counts. */
            CHECK(memset(area + 8 + d, 0x1A5, (size_t)n) == area + 8 + d);
            CHECK(same(area, expected, AREA));
        }
    }
}

static int sign(int value)
{
    return (value > 0) - (value < 0);
}

static void test_memcmp(void)
{
    fill(area, 7);
    for (int a = 0; a < 8; a++) {
        for (int b = 0; b < 8; b++) {
            for (int n = 0; n <= 70; n++) {
                for (int i = 0; i < n; i++) {
                    scratch[64 + b + i] = area[a + i];
                }
                CHECK(memcmp(area + a, scratch + 64 + b, (size_t)n) == 0);
                for (int at = 0; at < n; at += 5) {
                    /* Bytes compare as unsigned char. */
                    unsigned char saved = scratch[64 + b + at];
                    scratch[64 + b + at] = (unsigned char)(area[a + at] + 0x80);
                    int order = sign((int)area[a + at] - (int)scratch[64 + b + at]);
                    CHECK(sign(memcmp(area + a, scratch + 64 + b, (size_t)n)) == order);
                    CHECK(sign(memcmp(scratch + 64 + b, area + a, (size_t)n)) == -order);
                    scratch[64 + b + at] = saved;
                }
            }
        }
    }

    const unsigned char text[] = {1, 2, 0xF0, 4, 0xF0};
    CHECK(memchr(text, 0xF0, 5) == text + 2);
    CHECK(memchr(text, 0x1F0, 5) == text + 2);
    CHECK(memchr(text, 0xF0, 2) == NULL);
    CHECK(memchr(text, 1, 0) == NULL);
}

/* The terminator at every position after every alignment of the start. */
static void test_strlen(void)
{
    char text[AREA];
    for (int start = 0; start < 16; start++) {
        for (int length = 0; length < 100; length++) {
            for (int i = 0; i < AREA; i++) {
                text[i] = (char)(0x80 | (i & 0x7F));
            }
            text[start + length] = '\0';
            CHECK(strlen(text + start) == (size_t)length);
            CHECK(strnlen(text + start, (size_t)length + 5) == (size_t)length);
            CHECK(strnlen(text + start, (size_t)length / 2) == (size_t)length / 2);
        }
    }
    CHECK(strnlen("abc", 0) == 0);
}

static void test_strings(void)
{
    CHECK(strcmp("abc", "abc") == 0);
    CHECK(strcmp("abc", "abd") < 0);
    CHECK(strcmp("ab", "abc") < 0);
    CHECK(strcmp("abc", "ab") > 0);
    CHECK(strcmp("\x80", "\x01") > 0);
    CHECK(strcmp("", "") == 0);
    CHECK(strncmp("abcx", "abcy", 3) == 0);
    CHECK(strncmp("abcx", "abcy", 4) < 0);
    CHECK(strncmp("ab", "ab\0x", 4) == 0);
    CHECK(strncmp("a", "b", 0) == 0);
    CHECK(strncmp("\xff", "a", 1) > 0);

    char buffer[16];
    memset(buffer, 'z', sizeof(buffer));
    CHECK(strcpy(buffer, "hello") == buffer);
    CHECK(memcmp(buffer, "hello\0z", 7) == 0);
    memset(buffer, 'z', sizeof(buffer));
    CHECK(strncpy(buffer, "hi", 6) == buffer);
    CHECK(memcmp(buffer, "hi\0\0\0\0z", 7) == 0);
    memset(buffer, 'z', sizeof(buffer));
    strncpy(buffer, "hello", 3);
    CHECK(memcmp(buffer, "helz", 4) == 0);
    strncpy(buffer, "abc", 0);
    CHECK(buffer[0] == 'h');

    strcpy(buffer, "ab");
    CHECK(strcat(buffer, "cd") == buffer);
    CHECK(strcmp(buffer, "abcd") == 0);
    CHECK(strncat(buffer, "efgh", 2) == buffer);
    CHECK(strcmp(buffer, "abcdef") == 0);
    strncat(buffer, "x", 5);
    CHECK(strcmp(buffer, "abcdefx") == 0);
    strncat(buffer, "y", 0);
    CHECK(strcmp(buffer, "abcdefx") == 0);

    const char *text = "a/b/c";
    CHECK(strchr(text, '/') == text + 1);
    CHECK(strchr(text, '\0') == text + 5);
    CHECK(strchr(text, 'q') == NULL);
    CHECK(strrchr(text, '/') == text + 3);
    CHECK(strrchr(text, '\0') == text + 5);
    CHECK(strrchr(text, 'q') == NULL);
    CHECK(strchr("\xe9x", 0xe9) != NULL);

    CHECK(strstr("aaab", "aab") != NULL && strcmp(strstr("aaab", "aab"), "aab") == 0);
    CHECK(strstr(text, "") == text);
    CHECK(strstr("", "") != NULL);
    CHECK(strstr("abc", "abcd") == NULL);
    CHECK(strstr("abc", "c") != NULL && *strstr("abc", "c") == 'c');
    CHECK(strstr("", "a") == NULL);

    CHECK(strspn("aabbcx", "abc") == 5);
    CHECK(strspn("x", "") == 0);
    CHECK(strspn("abc", "abc") == 3);
    CHECK(strcspn("abc,def", ",;") == 3);
    CHECK(strcspn("abc", "") == 3);
    CHECK(strcspn("\xff\x01", "\x01") == 1);
    CHECK(strpbrk("abc;d", ";,") != NULL && *strpbrk("abc;d", ";,") == ';');
    CHECK(strpbrk("abc", "xyz") == NULL);
}

static void test_allocation(void)
{
    long live = kernel_live_blocks;

    char *copy = strdup("console");
    CHECK(copy != NULL && strcmp(copy, "console") == 0);
    free(copy);
    copy = strndup("console", 3);
    CHECK(copy != NULL && strcmp(copy, "con") == 0);
    free(copy);
    copy = strndup("ab", 10);
    CHECK(copy != NULL && strcmp(copy, "ab") == 0);
    free(copy);

    void *empty = malloc(0);
    CHECK(empty != NULL);
    free(empty);
    free(NULL);
    CHECK(malloc((size_t)-1) == NULL);
    CHECK(calloc((size_t)-1 / 2, 3) == NULL);

    unsigned char *zeros = calloc(10, 7);
    CHECK(zeros != NULL);
    for (int i = 0; zeros != NULL && i < 70; i++) {
        CHECK(zeros[i] == 0);
    }
    free(zeros);

    unsigned char *block = realloc(NULL, 20);
    CHECK(block != NULL);
    for (int i = 0; i < 20; i++) {
        block[i] = (unsigned char)i;
    }
    /* A block holds what the pool rounded up to: it stays. */
    CHECK(realloc(block, 30) == block);
    CHECK(realloc(block, 1) == block);
    unsigned char *grown = realloc(block, 1000);
    CHECK(grown != NULL);
    for (int i = 0; grown != NULL && i < 20; i++) {
        CHECK(grown[i] == i);
    }
    free(grown);

    CHECK(kernel_live_blocks == live);
}

static void test_numbers(void)
{
    char *end;
    const char *text;

    CHECK(abs(-5) == 5 && labs(-6L) == 6 && llabs(-7LL) == 7 && abs(3) == 3);

    text = "  -123xyz";
    CHECK(strtol(text, &end, 10) == -123 && end == text + 6);
    text = "+0x1fG";
    CHECK(strtol(text, &end, 0) == 31 && end == text + 5);
    text = "0x1f";
    CHECK(strtol(text, &end, 16) == 31 && end == text + 4);
    text = "0xg";
    CHECK(strtol(text, &end, 0) == 0 && end == text + 1);
    text = "0778";
    CHECK(strtol(text, &end, 0) == 63 && end == text + 3);
    text = "zZ";
    CHECK(strtol(text, &end, 36) == 35 * 36 + 35 && end == text + 2);
    text = "101";
    CHECK(strtol(text, &end, 2) == 5);
    text = "  -";
    CHECK(strtol(text, &end, 10) == 0 && end == text);
    text = "";
    CHECK(strtol(text, &end, 10) == 0 && end == text);
    text = "12";
    CHECK(strtol(text, &end, 1) == 0 && end == text);
    CHECK(strtol(text, &end, 37) == 0 && end == text);
    CHECK(strtol("12", NULL, 10) == 12);

    CHECK(strtoll("9223372036854775807", NULL, 10) == LLONG_MAX);
    CHECK(strtoll("9223372036854775808", NULL, 10) == LLONG_MAX);
    CHECK(strtoll("-9223372036854775808", NULL, 10) == LLONG_MIN);
    CHECK(strtoll("-9223372036854775809", NULL, 10) == LLONG_MIN);
    text = "99999999999999999999999999x";
    CHECK(strtoll(text, &end, 10) == LLONG_MAX && end == text + 26);
    CHECK(strtoull("18446744073709551615", NULL, 10) == ULLONG_MAX);
    CHECK(strtoull("18446744073709551616", NULL, 10) == ULLONG_MAX);
    CHECK(strtoull("-1", NULL, 10) == ULLONG_MAX);
    CHECK(strtoull("-2", NULL, 10) == ULLONG_MAX - 1);
    CHECK(strtoul("-1", NULL, 10) == ULONG_MAX);
    CHECK(strtol("-2147483648", NULL, 10) == (LONG_MAX == INT_MAX ? LONG_MIN : -2147483648L));

    CHECK(atoi("  42abc") == 42);
    CHECK(atoi("-2147483648") == INT_MIN);
    CHECK(atoi("99999999999") == INT_MAX);
    CHECK(atol("-17") == -17);
    CHECK(atoll("123456789012") == 123456789012LL);
}

static int compare_int(const void *a, const void *b)
{
    int x = *(const int *)a;
    int y = *(const int *)b;
    return (x > y) - (x < y);
}

/* Three-byte elements, ordered by their first byte. */
static int compare_triple(const void *a, const void *b)
{
    return (int)*(const unsigned char *)a - (int)*(const unsigned char *)b;
}

static void test_sorting(void)
{
    int values[257];
    for (int count = 0; count <= 257; count += (count < 20 ? 1 : 37)) {
        unsigned int state = (unsigned int)count * 2654435761u + 1;
        long sum = 0;
        for (int i = 0; i < count; i++) {
            state = state * 1103515245u + 12345u;
            values[i] = (int)(state >> 16) % 50 - 25;
            sum += values[i];
        }
        qsort(values, (size_t)count, sizeof(int), compare_int);
        for (int i = 1; i < count; i++) {
            CHECK(values[i - 1] <= values[i]);
        }
        for (int i = 0; i < count; i++) {
            sum -= values[i];
        }
        CHECK(sum == 0);
        for (int i = 0; i < count; i++) {
            int *found = bsearch(&values[i], values, (size_t)count, sizeof(int), compare_int);
            CHECK(found != NULL && *found == values[i]);
        }
        int missing = 1000;
        CHECK(bsearch(&missing, values, (size_t)count, sizeof(int), compare_int) == NULL);
        missing = -1000;
        CHECK(bsearch(&missing, values, (size_t)count, sizeof(int), compare_int) == NULL);
    }

    unsigned char triples[] = {9, 'a', 'b', 3, 'c', 'd', 7, 'e', 'f', 1, 'g', 'h'};
    qsort(triples, 4, 3, compare_triple);
    CHECK(memcmp(triples, "\x01gh\x03" "cd\x07" "ef\x09" "ab", 12) == 0);
}

/* snprintf into a buffer of size, which must give text and the return value of its length. */
#define CHECK_FORMAT(text, ...)                                                   \
    do {                                                                          \
        char out[128];                                                            \
        memset(out, '#', sizeof(out));                                            \
        int length = snprintf(out, sizeof(out), __VA_ARGS__);                     \
        CHECK(length == (int)strlen(text));                                       \
        CHECK(strcmp(out, text) == 0);                                            \
        if (strcmp(out, text) != 0) {                                             \
            printf("  got \"%s\", expected \"%s\"\n", out, text);                 \
        }                                                                         \
    } while (0)

static int forward(char *s, size_t n, const char *format, ...)
{
    va_list ap;
    va_start(ap, format);
    int result = vsnprintf(s, n, format, ap);
    va_end(ap);
    return result;
}

static void test_format(void)
{
    CHECK_FORMAT("plain", "plain");
    CHECK_FORMAT("", "");
    CHECK_FORMAT("100%", "100%%");
    CHECK_FORMAT("[42] [-7] [ff] [FF] [17]", "[%d] [%i] [%x] [%X] [%o]", 42, -7, 255, 255, 15);
    CHECK_FORMAT("4294967295", "%u", 4294967295u);
    CHECK_FORMAT("-1 255 -1 65535", "%hhd %hhu %hd %hu", 255, 255, 65535, 65535);
    CHECK_FORMAT("-9223372036854775808 18446744073709551615", "%lld %llu", LLONG_MIN, ULLONG_MAX);
    CHECK_FORMAT("-5 7 -3 12", "%ld %zu %td %jd", -5L, (size_t)7, (ptrdiff_t)-3, (intmax_t)12);
    CHECK_FORMAT("[  -42] [-42  ] [-0042] [+42] [ 42]", "[%5d] [%-5d] [%05d] [%+d] [% d]", -42, -42, -42,
                 42, 42);
    CHECK_FORMAT("[+42] [42   ]", "[%+ d] [%-05d]", 42, 42);
    CHECK_FORMAT("[  007] [0x1f] [017]", "[%5.3d] [%#x] [%#o]", 7, 31, 15);
    CHECK_FORMAT("[   ab] [ab   ] [abc]", "[%*s] [%*s] [%.*s]", 5, "ab", -5, "ab", 3, "abcdef");
    CHECK_FORMAT("[42]", "[%.*d]", -1, 42);
    CHECK_FORMAT("x Q y", "%c %c %c", 'x', 'Q', 'y');
    CHECK_FORMAT("abc", "%.3s", "abcdef");
    CHECK_FORMAT("3.142 2.50e+00 0.5", "%.3f %.2e %g", 3.14159, 2.5, 0.5);
    CHECK_FORMAT("1.500000", "%Lf", (long double)1.5);
    CHECK_FORMAT("1.250000", "%lf", 1.25);

    /* %n stores the count so far, at the requested width. */
    int count = 0;
    signed char small = 0;
    long long wide = 0;
    CHECK_FORMAT("abcdef", "abc%n%hhndef%lln", &count, &small, &wide);
    CHECK(count == 3 && small == 3 && wide == 6);

    /* Truncation: the result is the whole length, the buffer ends in a null byte. */
    char out[8];
    memset(out, '#', sizeof(out));
    CHECK(snprintf(out, 5, "abc%d", 12345) == 8);
    CHECK(strcmp(out, "abc1") == 0 && out[5] == '#');
    memset(out, '#', sizeof(out));
    CHECK(snprintf(out, 4, "%s!", "abcdef") == 7);
    CHECK(strcmp(out, "abc") == 0 && out[4] == '#');
    memset(out, '#', sizeof(out));
    CHECK(snprintf(out, 6, "%d", 12345) == 5);
    CHECK(strcmp(out, "12345") == 0);
    CHECK(snprintf(out, 5, "%d", 12345) == 5);
    CHECK(strcmp(out, "1234") == 0);
    CHECK(snprintf(out, 1, "%d", 7) == 1);
    CHECK(out[0] == '\0');
    memset(out, '#', sizeof(out));
    CHECK(snprintf(out, 0, "%d%s", 7, "abc") == 4);
    CHECK(out[0] == '#');
    CHECK(snprintf(NULL, 0, "%05d", 3) == 5);
    count = 0;
    CHECK(snprintf(out, 3, "abcdef%n", &count) == 6 && count == 6);

    /* Unsupported conversions fail, with what came before stored and terminated. */
    memset(out, '#', sizeof(out));
    CHECK(snprintf(out, sizeof(out), "ab%a", 1.0) == -1);
    CHECK(strcmp(out, "ab") == 0);
    CHECK(snprintf(out, sizeof(out), "%ls", (void *)0) == -1);
    CHECK(snprintf(out, sizeof(out), "%Ld", 1) == -1);
    CHECK(snprintf(out, sizeof(out), "abc%") == -1);

    char buffer[32];
    CHECK(forward(buffer, sizeof(buffer), "%s=%d", "x", 5) == 3);
    CHECK(strcmp(buffer, "x=5") == 0);
}

int main(void)
{
    test_memcpy();
    test_memmove();
    test_memset();
    test_memcmp();
    test_strlen();
    test_strings();
    test_allocation();
    test_numbers();
    test_sorting();
    test_format();

    if (failures != 0) {
        printf("%d checks failed\n", failures);
        return 1;
    }
    printf("libc host test passed\n");
    return 0;
}
