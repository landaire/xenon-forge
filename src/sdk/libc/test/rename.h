/*
 * Host test names of the library's functions, so that the host C library
 * keeps its own. libc.h and test.c include it before the headers.
 */

#ifndef XBOX360_LIBC_TEST_RENAME_H
#define XBOX360_LIBC_TEST_RENAME_H

#define memcpy   xlibc_memcpy
#define memmove  xlibc_memmove
#define memset   xlibc_memset
#define memcmp   xlibc_memcmp
#define memchr   xlibc_memchr
#define strlen   xlibc_strlen
#define strnlen  xlibc_strnlen
#define strcmp   xlibc_strcmp
#define strncmp  xlibc_strncmp
#define strcpy   xlibc_strcpy
#define strncpy  xlibc_strncpy
#define strcat   xlibc_strcat
#define strncat  xlibc_strncat
#define strchr   xlibc_strchr
#define strrchr  xlibc_strrchr
#define strstr   xlibc_strstr
#define strspn   xlibc_strspn
#define strcspn  xlibc_strcspn
#define strpbrk  xlibc_strpbrk
#define strdup   xlibc_strdup
#define strndup  xlibc_strndup
#define malloc   xlibc_malloc
#define calloc   xlibc_calloc
#define realloc  xlibc_realloc
#define free     xlibc_free
#define abs      xlibc_abs
#define labs     xlibc_labs
#define llabs    xlibc_llabs
#define strtol   xlibc_strtol
#define strtoll  xlibc_strtoll
#define strtoul  xlibc_strtoul
#define strtoull xlibc_strtoull
#define atoi     xlibc_atoi
#define atol     xlibc_atol
#define atoll    xlibc_atoll
#define qsort    xlibc_qsort
#define bsearch  xlibc_bsearch
#define snprintf  xlibc_snprintf
#define vsnprintf xlibc_vsnprintf

#endif
