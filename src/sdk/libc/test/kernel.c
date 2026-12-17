/*
 * The kernel exports that the library calls, for the host test. This file
 * includes none of the library's headers: it declares the host C library
 * functions it uses.
 *
 * _vsnprintf and _vscprintf take what vsnprintf.c passes, one conversion
 * with its argument in a slot, and format it with the host's snprintf the
 * way the kernel's formatter writes into a buffer: what fits, then -1 if
 * it did not all fit.
 */

#include <stddef.h>
#include <stdint.h>

int snprintf(char *s, size_t n, const char *format, ...);
void *malloc(size_t size);
void free(void *block);
void abort(void) __attribute__((noreturn));

/* Live blocks, for the test's leak check. */
long kernel_live_blocks;

typedef union {
    unsigned long long integer;
    double real;
} slot;

/* The pool rounds a request up to its blocks; the size before the block stands in for its header. */
void *ExAllocatePoolWithTag(unsigned long NumberOfBytes, unsigned long Tag)
{
    if (NumberOfBytes == 0 || Tag != 0x6C696263u) {
        abort();
    }
    unsigned long size = (NumberOfBytes + 31) & ~31ul;
    unsigned long *block = malloc(size + 16);
    if (block == NULL) {
        return NULL;
    }
    block[0] = size;
    kernel_live_blocks++;
    return (char *)block + 16;
}

void ExFreePool(void *P)
{
    if (P == NULL) {
        abort();
    }
    kernel_live_blocks--;
    free((char *)P - 16);
}

unsigned long ExQueryPoolBlockSize(void *PoolBlock)
{
    return *(unsigned long *)((char *)PoolBlock - 16);
}

/* The host's text of one kernel conversion: I64 is ll. */
static int format(char *text, size_t size, const char *spec, const slot *argument)
{
    char host[48];
    size_t at = 0;
    for (const char *p = spec; *p != '\0'; p++) {
        if (p[0] == 'I' && p[1] == '6' && p[2] == '4') {
            host[at++] = 'l';
            host[at++] = 'l';
            p += 2;
        } else {
            host[at++] = *p;
        }
    }
    host[at] = '\0';

    switch (host[at - 1]) {
    case 'd':
    case 'i':
        return snprintf(text, size, host, (long long)argument->integer);
    case 'o':
    case 'u':
    case 'x':
    case 'X':
        return snprintf(text, size, host, argument->integer);
    case 'c':
        return snprintf(text, size, host, (int)argument->integer);
    case 's':
        return snprintf(text, size, host, (const char *)(uintptr_t)argument->integer);
    case 'p':
        return snprintf(text, size, host, (void *)(uintptr_t)argument->integer);
    case 'e':
    case 'E':
    case 'f':
    case 'g':
    case 'G':
        return snprintf(text, size, host, argument->real);
    default:
        abort();
    }
}

int _vsnprintf(char *Buffer, unsigned long Count, const char *Format, void *ArgList)
{
    char text[4096];
    int length = format(text, sizeof(text), Format, ArgList);
    if (length < 0 || (size_t)length >= sizeof(text)) {
        abort();
    }

    unsigned long stored = (unsigned long)length < Count ? (unsigned long)length : Count;
    for (unsigned long i = 0; i < stored; i++) {
        Buffer[i] = text[i];
    }
    if ((unsigned long)length > Count) {
        return -1;
    }
    if ((unsigned long)length < Count) {
        Buffer[length] = '\0';
    }
    return length;
}

int _vscprintf(const char *Format, void *ArgList)
{
    char text[4096];
    return format(text, sizeof(text), Format, ArgList);
}
