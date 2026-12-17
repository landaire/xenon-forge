/*
 * String and memory functions of the console C library (src/sdk/libc).
 * Only the functions below exist.
 */

#ifndef XBOX360_LIBC_STRING_H
#define XBOX360_LIBC_STRING_H

#define __need_size_t
#define __need_NULL
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#define XBOX360_LIBC_RESTRICT
#else
#define XBOX360_LIBC_RESTRICT restrict
#endif

void *memcpy(void *XBOX360_LIBC_RESTRICT dest, const void *XBOX360_LIBC_RESTRICT src, size_t n);
void *memmove(void *dest, const void *src, size_t n);
void *memset(void *dest, int c, size_t n);
int memcmp(const void *a, const void *b, size_t n);
void *memchr(const void *s, int c, size_t n);

size_t strlen(const char *s);
/* POSIX: the length of s, at most n. */
size_t strnlen(const char *s, size_t n);
int strcmp(const char *a, const char *b);
int strncmp(const char *a, const char *b, size_t n);
char *strcpy(char *XBOX360_LIBC_RESTRICT dest, const char *XBOX360_LIBC_RESTRICT src);
char *strncpy(char *XBOX360_LIBC_RESTRICT dest, const char *XBOX360_LIBC_RESTRICT src, size_t n);
char *strcat(char *XBOX360_LIBC_RESTRICT dest, const char *XBOX360_LIBC_RESTRICT src);
char *strncat(char *XBOX360_LIBC_RESTRICT dest, const char *XBOX360_LIBC_RESTRICT src, size_t n);
char *strchr(const char *s, int c);
char *strrchr(const char *s, int c);
char *strstr(const char *haystack, const char *needle);
size_t strspn(const char *s, const char *accept);
size_t strcspn(const char *s, const char *reject);
char *strpbrk(const char *s, const char *accept);
/* Copies in memory from malloc (<stdlib.h>), which free releases. */
char *strdup(const char *s);
char *strndup(const char *s, size_t n);

#undef XBOX360_LIBC_RESTRICT
#ifdef __cplusplus
}
#endif

#endif
