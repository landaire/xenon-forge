/* The thread that runs. */

#ifndef XBOX360_XBOXKRNL_THREAD_H
#define XBOX360_XBOXKRNL_THREAD_H

#include <xbox360/base.h>

XBOX360_EXTERN_C_START

/* The object of the thread that runs: the word at 0x100 of the processor control region (r13). */
static inline PVOID
KeGetCurrentThread(VOID) {
    PVOID Thread;

    __asm__("lwz %0, 0x100(13)" : "=r"(Thread));
    return Thread;
}

XBOX360_EXTERN_C_END

#endif
