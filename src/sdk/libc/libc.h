/*
 * Internal declarations of the console C library.
 *
 * The library compiles with -ffreestanding -fno-builtin, so that clang
 * never turns its loops into calls of the functions they implement, and
 * with -ffunction-sections, so that --gc-sections keeps only the functions
 * a module reaches.
 *
 * Every public function is weak. A module's own definition of one, such as
 * a memcpy of its own, replaces it, and the weak mem functions of Rust's
 * compiler_builtins link beside them.
 *
 * The host test (test/) compiles the same sources for the host with
 * XBOX360_LIBC_HOST_TEST: test/rename.h gives every public function another
 * name, so that the host C library stays in place, and the test defines the
 * kernel exports. Sources include this header first, so that the names
 * change in the library's headers too.
 */

#ifndef XBOX360_LIBC_INTERNAL_H
#define XBOX360_LIBC_INTERNAL_H

#ifdef XBOX360_LIBC_HOST_TEST
#include "test/rename.h"
#endif

#include <stddef.h>
#include <stdint.h>

#define LIBC_WEAK   __attribute__((weak))
#define LIBC_HIDDEN __attribute__((visibility("hidden")))

/*
 * The unit of the word-at-a-time loops: 64 bits for powerpc64 ILP32 code
 * (_XBOX_VER) and 64-bit hosts, otherwise 32. The host test forces 32 bits
 * with LIBC_TEST_WORD32. Accesses through it may alias any object.
 */
#if (defined(_XBOX_VER) || UINTPTR_MAX > 0xFFFFFFFFu) && !defined(LIBC_TEST_WORD32)
typedef uint64_t __attribute__((__may_alias__)) libc_word;
#else
typedef uint32_t __attribute__((__may_alias__)) libc_word;
#endif

#define LIBC_WORD_SIZE  sizeof(libc_word)
#define LIBC_WORD_MASK  ((uintptr_t)LIBC_WORD_SIZE - 1)
/* 0x01 and 0x80 in every byte of a word. */
#define LIBC_WORD_ONES  ((libc_word)-1 / 0xFF)
#define LIBC_WORD_HIGHS (LIBC_WORD_ONES << 7)

/* Whether a and b have the same offset in a word. */
#define LIBC_CO_ALIGNED(a, b) ((((uintptr_t)(a) ^ (uintptr_t)(b)) & LIBC_WORD_MASK) == 0)

/* Copies n bytes from s to d, lowest address first: also correct when d is below s. */
LIBC_HIDDEN void __libc_copy_forward(unsigned char *d, const unsigned char *s, size_t n);

/* The tag of the pool blocks of malloc: 'libc' in memory order. */
#define LIBC_POOL_TAG 0x6C696263u

#ifdef XBOX360_LIBC_HOST_TEST
/* The kernel exports, which test/kernel.c defines for the host. */
void *ExAllocatePoolWithTag(unsigned long NumberOfBytes, unsigned long Tag);
void ExFreePool(void *P);
unsigned long ExQueryPoolBlockSize(void *PoolBlock);
int _vsnprintf(char *Buffer, unsigned long Count, const char *Format, void *ArgList);
int _vscprintf(const char *Format, void *ArgList);
#else
#include <xbox360/xboxkrnl.h>
#endif

#endif
