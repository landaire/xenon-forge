/*
 * XAM loader, system, Win32-style, automation, media and play timer imports.
 */

#ifndef XBOX360_XAM_SYSTEM_H
#define XBOX360_XAM_SYSTEM_H

#include <xbox360/xboxkrnl/ntdef.h>
#include <xbox360/xam/xamdef.h>

XBOX360_EXTERN_C_START

/* Wait time without limit. */
#define INFINITE 0xFFFFFFFF

/* Results of WaitForSingleObject. */
#define WAIT_OBJECT_0    0x00000000
#define WAIT_ABANDONED_0 0x00000080
#define WAIT_TIMEOUT     0x00000102
#define WAIT_FAILED      0xFFFFFFFF

/* Flags of RtlAllocateHeap and RtlFreeHeap. */
#define HEAP_ZERO_MEMORY 0x00000008

/* Options of DuplicateHandle. */
#define DUPLICATE_CLOSE_SOURCE 0x00000001
#define DUPLICATE_SAME_ACCESS  0x00000002

/* CreateFileA result of a failed call. */
#define INVALID_HANDLE_VALUE ((HANDLE)(LONG_PTR)-1)

/* Creation disposition of CreateFileA. */
typedef enum _CREATION_DISPOSITION {
    CREATE_NEW = 1,
    CREATE_ALWAYS = 2,
    OPEN_EXISTING = 3,
    OPEN_ALWAYS = 4,
    TRUNCATE_EXISTING = 5
} CREATION_DISPOSITION;

/* Date and time, as GetLocalTime stores it. */
typedef struct _SYSTEMTIME {
    WORD wYear;
    WORD wMonth;
    WORD wDayOfWeek;
    WORD wDay;
    WORD wHour;
    WORD wMinute;
    WORD wSecond;
    WORD wMilliseconds;
} SYSTEMTIME, *PSYSTEMTIME;

C_ASSERT(sizeof(SYSTEMTIME) == 0x10);

/* Video mode, filled by XGetVideoMode. Layout from Xenia. */
typedef struct _XVIDEO_MODE {
    DWORD dwDisplayWidth;
    DWORD dwDisplayHeight;
    /* Nonzero for an interlaced mode. */
    BOOL fIsInterlaced;
    /* Nonzero for a 16:9 display. */
    BOOL fIsWideScreen;
    /* Nonzero for a high definition mode. */
    BOOL fIsHiDef;
    FLOAT RefreshRate;
    DWORD VideoStandard;
    DWORD Reserved[5];
} XVIDEO_MODE, *PXVIDEO_MODE;

C_ASSERT(sizeof(XVIDEO_MODE) == 0x30);
C_ASSERT(__builtin_offsetof(XVIDEO_MODE, RefreshRate) == 0x14);

/* Record of XamPlayTimerGetData and XamPlayTimerSetData. */
typedef struct _XPLAY_TIMER_DATA {
    /* Next reset, written by XamPlayTimerGetNextResetDate. */
    DWORD NextReset[2];
    /* Period flags: 0 is off, 2 daily, 4 weekly. */
    DWORD Period;
    /* Play time allowed per period, in milliseconds. */
    DWORD Allowance;
    /* Play time remaining in the period, in milliseconds. */
    DWORD Remaining;
} XPLAY_TIMER_DATA, *PXPLAY_TIMER_DATA;

C_ASSERT(sizeof(XPLAY_TIMER_DATA) == 0x14);
C_ASSERT(__builtin_offsetof(XPLAY_TIMER_DATA, Remaining) == 0x10);

/* A kind of file of the XAM cache (XamCacheFetchFile, XamCacheReset). */
typedef enum _XAM_CACHE_FILE_TYPE {
    XAM_CACHE_TICKETS = 8,
    XAM_CACHE_UNKNOWN_18 = 0x18,
} XAM_CACHE_FILE_TYPE;

XBOX360_EXTERN_C_END

#endif
