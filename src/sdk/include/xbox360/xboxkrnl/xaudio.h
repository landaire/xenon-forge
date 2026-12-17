/*
 * Audio render driver.
 */

#ifndef XBOX360_XBOXKRNL_XAUDIO_H
#define XBOX360_XBOXKRNL_XAUDIO_H

#include <xbox360/xboxkrnl/ntdef.h>

XBOX360_EXTERN_C_START

/* Argument of a render driver client callback, built for each frame. */
typedef struct _XAUDIORENDERDRVCALLBACKDATA {
    PVOID Context;
} XAUDIORENDERDRVCALLBACKDATA, *PXAUDIORENDERDRVCALLBACKDATA;

C_ASSERT(sizeof(XAUDIORENDERDRVCALLBACKDATA) == 4);

typedef VOID (*PXAUDIORENDERDRVCALLBACK)(PXAUDIORENDERDRVCALLBACKDATA CallbackData);

/* Render driver client: the callback runs once per audio frame. */
typedef struct _XAUDIORENDERDRVCLIENT {
    PXAUDIORENDERDRVCALLBACK Callback;
    PVOID Context;
} XAUDIORENDERDRVCLIENT, *PXAUDIORENDERDRVCLIENT;

C_ASSERT(sizeof(XAUDIORENDERDRVCLIENT) == 8);

XBOX360_EXTERN_C_END

#endif
