/*
 * Executive: pool memory, threads, notifications, configuration settings,
 * events, semaphores, waits and the loaded image name.
 */

#ifndef XBOX360_XBOXKRNL_EX_H
#define XBOX360_XBOXKRNL_EX_H

#include <xbox360/xboxkrnl/ntdef.h>
#include <xbox360/xboxkrnl/ke.h>

XBOX360_EXTERN_C_START

/*
 * Pool of ExAllocatePoolTypeWithTag. CurrentProcessPool selects the title
 * pool for a title thread and the system pool otherwise.
 */
typedef enum _POOL_TYPE {
    CurrentProcessPool = 0,
    TitlePool = 1,
    SystemPool = 2,
    TitleDebugPool = 3,
    SystemDebugPool = 4,
} POOL_TYPE;

/*
 * CreationFlags of ExCreateThread. Bits 24 to 29 select the hardware
 * threads the new thread may run on.
 */
#define EX_CREATE_FLAG_SUSPENDED           0x00000001
#define EX_CREATE_FLAG_SYSTEM              0x00000002
/* Allocate the TLS data block with the thread and copy the TLS template into it. */
#define EX_CREATE_FLAG_TLS_DATA            0x00000008
/* Priority class 13; takes precedence over EX_CREATE_FLAG_PRIORITY_CLASS_LOW. */
#define EX_CREATE_FLAG_PRIORITY_CLASS_HIGH 0x00000020
/* Priority class 5. */
#define EX_CREATE_FLAG_PRIORITY_CLASS_LOW  0x00000040
/* ThreadHandle receives a referenced thread object instead of a handle. */
#define EX_CREATE_FLAG_RETURN_KTHREAD      0x00000080
/* Entry thread of a title. */
#define EX_CREATE_FLAG_TITLE_ENTRY         0x00000100
/* A debug monitor does not stop the thread. */
#define EX_CREATE_FLAG_EXEMPT_FROM_STOPS   0x00000200
/* A debug monitor does not debug the thread. */
#define EX_CREATE_FLAG_NOT_DEBUGGABLE      0x00000400
#define EX_CREATE_FLAG_PROCESSOR0          0x01000000
#define EX_CREATE_FLAG_PROCESSOR1          0x02000000
#define EX_CREATE_FLAG_PROCESSOR2          0x04000000
#define EX_CREATE_FLAG_PROCESSOR3          0x08000000
#define EX_CREATE_FLAG_PROCESSOR4          0x10000000
#define EX_CREATE_FLAG_PROCESSOR5          0x20000000
#define EX_CREATE_AFFINITY_SHIFT           24

/*
 * Thread notification. The routine gets Creating 1 when the thread starts
 * and 0 when it ends. Routines of higher Priority run first. The kernel
 * owns ListEntry while the record is registered.
 */
struct _EX_THREAD_REGISTRATION;

typedef VOID (*PEX_THREAD_NOTIFICATION_ROUTINE)(
    struct _EX_THREAD_REGISTRATION *Registration,
    PKTHREAD Thread,
    BOOLEAN Creating
);

typedef struct _EX_THREAD_REGISTRATION {
    PEX_THREAD_NOTIFICATION_ROUTINE NotificationRoutine;
    LONG Priority;
    LIST_ENTRY ListEntry;
} EX_THREAD_REGISTRATION, *PEX_THREAD_REGISTRATION;

C_ASSERT(sizeof(EX_THREAD_REGISTRATION) == 16);
C_ASSERT(__builtin_offsetof(EX_THREAD_REGISTRATION, ListEntry) == 8);

/* Title termination notification, laid out as EX_THREAD_REGISTRATION. */
struct _EX_TITLE_TERMINATE_REGISTRATION;

typedef VOID (*PEX_TITLE_TERMINATE_ROUTINE)(struct _EX_TITLE_TERMINATE_REGISTRATION *Registration);

typedef struct _EX_TITLE_TERMINATE_REGISTRATION {
    PEX_TITLE_TERMINATE_ROUTINE NotificationRoutine;
    LONG Priority;
    LIST_ENTRY ListEntry;
} EX_TITLE_TERMINATE_REGISTRATION, *PEX_TITLE_TERMINATE_REGISTRATION;

C_ASSERT(sizeof(EX_TITLE_TERMINATE_REGISTRATION) == 16);
C_ASSERT(__builtin_offsetof(EX_TITLE_TERMINATE_REGISTRATION, ListEntry) == 8);

/*
 * Categories of the configuration settings. Setting 0 of a category is the
 * whole category record.
 */
#define XCONFIG_STATIC_CATEGORY               0
#define XCONFIG_STATISTIC_CATEGORY            1
#define XCONFIG_SECURED_CATEGORY              2
#define XCONFIG_USER_CATEGORY                 3
#define XCONFIG_XNET_MACHINE_ACCOUNT_CATEGORY 4
#define XCONFIG_XNET_PARAMETERS_CATEGORY      5
#define XCONFIG_MEDIA_CENTER_CATEGORY         6
#define XCONFIG_CONSOLE_CATEGORY              7
#define XCONFIG_DVD_CATEGORY                  8
#define XCONFIG_IPTV_CATEGORY                 9
#define XCONFIG_SYSTEM_CATEGORY               10

/* Settings of XCONFIG_SECURED_CATEGORY. */
#define XCONFIG_SECURED_GAME_REGION  3
#define XCONFIG_SECURED_SYSTEM_FLAGS 6

/* Settings of XCONFIG_USER_CATEGORY. */
#define XCONFIG_USER_RETAIL_FLAGS 12

/* Services of ExDebugMonitorService. */
#define ExDmRegisterDebugMonitor      0
#define ExDmGetDebugMonitorData       1
#define ExDmEnableProfiling           2
#define ExDmGetHvStatistics           3
#define ExDmGetCdRomEmulationRoutines 4
#define ExDmGetCdRomSenseData         5
#define ExDmGetPreDebugRoutine        6
#define ExDmSetDvdEmulationMode       7
#define ExDmQueryDevkitStatistics     8

/* Sizes of ExLoadedImageName and ExLoadedCommandLine. */
#define EX_LOADED_IMAGE_NAME_SIZE   256
#define EX_LOADED_COMMAND_LINE_SIZE 512

struct _EXCEPTION_RECORD;
struct _CONTEXT;

/* Largest image of ExExpansionInstall, and the multiple its size must be. */
#define EX_EXPANSION_MAX_SIZE       0x10000
#define EX_EXPANSION_SIZE_ALIGNMENT 128

XBOX360_EXTERN_C_END

#endif
