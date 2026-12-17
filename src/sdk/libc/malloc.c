/*
 * The heap is the kernel pool. ExAllocatePoolWithTag allocates from the
 * pool of the calling thread's process: the title pool, whose pages come
 * from the title's memory, for title threads, and the system pool for
 * system threads (ex/pool.c, PoolTypeThread). ExFreePool finds the pool of
 * a block from its address, so a block may be freed from either kind of
 * thread. Blocks are 8-byte aligned; large ones are whole pages.
 */

#include "libc.h"

#include <stdlib.h>
#include <string.h>

/*
 * The pool takes no empty request, and rounding a request near 4 GB up to
 * pages would wrap: requests of more than half the address space fail.
 */
#define LIBC_MAX_REQUEST ((size_t)-1 / 2)

LIBC_WEAK void *malloc(size_t size)
{
    if (size == 0) {
        size = 1;
    }
    if (size > LIBC_MAX_REQUEST) {
        return NULL;
    }
    return ExAllocatePoolWithTag(size, LIBC_POOL_TAG);
}

LIBC_WEAK void *calloc(size_t count, size_t size)
{
    if (size != 0 && count > (size_t)-1 / size) {
        return NULL;
    }

    void *block = malloc(count * size);
    if (block != NULL) {
        memset(block, 0, count * size);
    }
    return block;
}

/*
 * Keeps the block when it already holds size bytes (the pool rounds
 * requests up); otherwise moves the contents to a new block. A size of 0
 * keeps a block as malloc(0) does.
 */
LIBC_WEAK void *realloc(void *block, size_t size)
{
    if (block == NULL) {
        return malloc(size);
    }

    size_t old_size = ExQueryPoolBlockSize(block);
    if (size <= old_size) {
        return block;
    }

    void *moved = malloc(size);
    if (moved != NULL) {
        memcpy(moved, block, old_size);
        ExFreePool(block);
    }
    return moved;
}

LIBC_WEAK void free(void *block)
{
    if (block != NULL) {
        ExFreePool(block);
    }
}
