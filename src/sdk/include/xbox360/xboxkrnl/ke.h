/*
 * Kernel executive (Ke): dispatcher objects (semaphores, timers, DPCs),
 * spin locks, interrupt levels, waits, threads and processor registers.
 */

#ifndef XBOX360_XBOXKRNL_KE_H
#define XBOX360_XBOXKRNL_KE_H

#include <xbox360/base.h>
#include <xbox360/xboxkrnl/ntdef.h>

XBOX360_EXTERN_C_START

/* Interrupt request levels. */
#define PASSIVE_LEVEL  0
#define APC_LEVEL      1
#define DISPATCH_LEVEL 2

/* KeSetEvent priority increment for the waiters an event releases. */
#define EVENT_INCREMENT 1

/* Bug check codes; codes not named here are module-specific. */
#define KMODE_EXCEPTION_NOT_HANDLED 0x0000001E

/* KeTlsAlloc result when no index is free. */
#define TLS_OUT_OF_INDEXES 0xFFFFFFFF

/* A set of hardware threads; bit n is hardware thread n. */
typedef ULONG KAFFINITY, *PKAFFINITY;

/* Spin lock: one word, 0 when free. */
typedef ULONG_PTR KSPIN_LOCK, *PKSPIN_LOCK;

/* Process type of a thread, as KeGetCurrentProcessType reports it. */
typedef enum _KPROCESS_TYPE {
    PROCESS_TYPE_IDLE = 0,
    /* The title process. */
    PROCESS_TYPE_TITLE = 1,
    PROCESS_TYPE_SYSTEM = 2,
} KPROCESS_TYPE;

typedef enum _TIMER_TYPE {
    /* Stays signaled until set again and releases every waiter. */
    NotificationTimer = 0,
    /* Releases one waiter and resets itself. */
    SynchronizationTimer = 1,
} TIMER_TYPE;

/* How an interrupt is triggered (KeInitializeInterrupt). */
typedef enum _KINTERRUPT_MODE {
    LevelSensitive = 0,
} KINTERRUPT_MODE;

/* The step of a page relocation that the KeSetPageRelocationCallback callback is called for. */
typedef enum _KPAGE_RELOCATION_PHASE {
    PageRelocationPrepare = 0,
    PageRelocationCopied = 1,
    PageRelocationComplete = 2,
} KPAGE_RELOCATION_PHASE;

/* How a wait on several objects ends. */
typedef enum _WAIT_TYPE {
    /* When every object is signaled. */
    WaitAll = 0,
    /* When any object is signaled; the status is STATUS_WAIT_0 plus its index. */
    WaitAny = 1,
} WAIT_TYPE;

/* Why a thread waits. */
typedef enum _KWAIT_REASON {
    Executive = 0,
    DelayExecution = 1,
    Suspended = 2,
    UserRequest = 3,
    WrQueue = 4,
    WrFsCacheIn = 5,
    WrFsCacheOut = 6,
    WrExecutive = 7,
    WrCriticalSection = 8,
} KWAIT_REASON;

typedef struct _KSEMAPHORE {
    DISPATCHER_HEADER Header;
    LONG Limit;
} KSEMAPHORE, *PKSEMAPHORE;

C_ASSERT(sizeof(KSEMAPHORE) == 0x14);

struct _KDPC;

/* Routine of a deferred procedure call. */
typedef VOID (*PKDEFERRED_ROUTINE)(
    struct _KDPC *Dpc,
    PVOID DeferredContext,
    PVOID SystemArgument1,
    PVOID SystemArgument2);

/*
 * Deferred procedure call. InsertedNumber is the hardware thread whose
 * queue holds the DPC plus one, 0 when not queued. TargetNumber is the
 * hardware thread that runs it plus one, 0 for the one that queues it;
 * KeInitializeDpc clears it, so set it afterwards.
 */
typedef struct _KDPC {
    SHORT Type;
    UCHAR InsertedNumber;
    UCHAR TargetNumber;
    LIST_ENTRY DpcListEntry;
    PKDEFERRED_ROUTINE DeferredRoutine;
    PVOID DeferredContext;
    PVOID SystemArgument1;
    PVOID SystemArgument2;
} KDPC, *PKDPC;

C_ASSERT(__builtin_offsetof(KDPC, TargetNumber) == 3);
C_ASSERT(__builtin_offsetof(KDPC, DeferredRoutine) == 0x0C);
C_ASSERT(sizeof(KDPC) == 0x1C);

typedef struct _KTIMER {
    DISPATCHER_HEADER Header;
    ULARGE_INTEGER DueTime;
    LIST_ENTRY TimerListEntry;
    PKDPC Dpc;
    LONG Period;
} KTIMER, *PKTIMER;

C_ASSERT(__builtin_offsetof(KTIMER, DueTime) == 0x10);
C_ASSERT(__builtin_offsetof(KTIMER, TimerListEntry) == 0x18);
C_ASSERT(__builtin_offsetof(KTIMER, Dpc) == 0x20);
C_ASSERT(sizeof(KTIMER) == 0x28);

/* Links a waiting thread to one object of its wait. */
typedef struct _KWAIT_BLOCK {
    LIST_ENTRY WaitListEntry;
    struct _KTHREAD *Thread;
    PVOID Object;
    struct _KWAIT_BLOCK *NextWaitBlock;
    USHORT WaitKey;
    USHORT WaitType;
} KWAIT_BLOCK, *PKWAIT_BLOCK;

C_ASSERT(__builtin_offsetof(KWAIT_BLOCK, WaitKey) == 0x14);
C_ASSERT(sizeof(KWAIT_BLOCK) == 0x18);

/* Start routine of a thread. */
typedef VOID (*PKSTART_ROUTINE)(PVOID StartContext);

/* Routine that a new thread runs first; it calls StartRoutine(StartContext). */
typedef VOID (*PKSYSTEM_ROUTINE)(PKSTART_ROUTINE StartRoutine, PVOID StartContext);

/* Routine that KeIpiGenericCall runs on every processor. */
typedef ULONG_PTR (*PKIPI_BROADCAST_WORKER)(ULONG_PTR Argument);

/*
 * Registers the kernel saves on an interrupt or exception, up to the last
 * field in use.
 */
typedef struct _KTRAP_FRAME {
    ULONG StackFrameHeader[0x14];
    ULONGLONG Gpr[32];
    /* Exception record or interrupt state. */
    ULONG Reserved1[0x14];
    ULONGLONG Ctr;
    ULONG Lr;
    ULONG Iar;
    ULONG Cr;
    /* Low word of the saved MSR. */
    ULONG Msr;
    ULONG Xer;
    ULONG UserModeState;
} KTRAP_FRAME, *PKTRAP_FRAME;

C_ASSERT(__builtin_offsetof(KTRAP_FRAME, Gpr) == 0x50);
C_ASSERT(__builtin_offsetof(KTRAP_FRAME, Lr) == 0x1A8);
C_ASSERT(__builtin_offsetof(KTRAP_FRAME, Iar) == 0x1AC);
C_ASSERT(__builtin_offsetof(KTRAP_FRAME, Msr) == 0x1B4);
C_ASSERT(__builtin_offsetof(KTRAP_FRAME, Xer) == 0x1B8);
C_ASSERT(sizeof(KTRAP_FRAME) == 0x1C0);

/*
 * Thread object, up to the last field in use. The kernel allocates it and
 * frees it after the thread ends.
 */
typedef struct _KTHREAD {
    /* SignalState is nonzero once the thread has ended. */
    DISPATCHER_HEADER Header;
    UCHAR Reserved1[0x48];
    /* 1 ms clock ticks that the thread ran. */
    ULONG RunTime;
    /* Highest address of the stack. */
    PVOID StackBase;
    /* Lowest address of the stack. */
    PVOID StackLimit;
    /* Frame the thread saved when it last stopped running. */
    PVOID SwitchFrame;
    /* Thread local storage block. */
    PVOID TlsData;
    UCHAR Reserved2[4];
    UCHAR Priority;
    UCHAR Reserved3;
    /* KPROCESS_TYPE of the process that owns the thread. */
    UCHAR ProcessType;
    /* KPROCESS_TYPE that KeGetCurrentProcessType reports for the thread. */
    UCHAR CurrentProcessType;
    UCHAR Reserved4[0x10];
    /* Process that owns the thread. */
    struct _KPROCESS *Process;
    UCHAR Reserved5[0x30];
    UCHAR PriorityDecrement;
    UCHAR BasePriority;
    UCHAR Reserved6;
    UCHAR Saturation;
    UCHAR SuspendCount;
    UCHAR Reserved7[2];
    /* Hardware thread the thread runs or last ran on. */
    UCHAR CurrentProcessor;
    UCHAR Reserved8[9];
    /* Priority that KeSetBasePriorityThread adds its increment to. */
    UCHAR ProcessPriority;
    /* Highest base priority that KeSetBasePriorityThread sets. */
    UCHAR PriorityLimit;
    UCHAR Reserved9[0x45];
    /* Link in the thread list of the process. */
    LIST_ENTRY ThreadListEntry;
    UCHAR Reserved10[0x18];
    /* Creation time as a FILETIME. */
    ULARGE_INTEGER CreateTime;
    UCHAR Reserved11[8];
    NTSTATUS ExitStatus;
    UCHAR Reserved12[8];
    ULONG UniqueThread;
    PVOID StartAddress;
    UCHAR Reserved13[8];
    /* Word for the debug monitor's own use. */
    ULONG DebugMonitorData;
    /* Win32 last error. */
    ULONG LastWin32ErrorCode;
    UCHAR Reserved14[8];
    /* ExCreateThread creation flags. */
    ULONG CreateOptions;
} KTHREAD, *PKTHREAD;

C_ASSERT(__builtin_offsetof(KTHREAD, RunTime) == 0x58);
C_ASSERT(__builtin_offsetof(KTHREAD, TlsData) == 0x68);
C_ASSERT(__builtin_offsetof(KTHREAD, Priority) == 0x70);
C_ASSERT(__builtin_offsetof(KTHREAD, CurrentProcessType) == 0x73);
C_ASSERT(__builtin_offsetof(KTHREAD, Process) == 0x84);
C_ASSERT(__builtin_offsetof(KTHREAD, PriorityDecrement) == 0xB8);
C_ASSERT(__builtin_offsetof(KTHREAD, SuspendCount) == 0xBC);
C_ASSERT(__builtin_offsetof(KTHREAD, CurrentProcessor) == 0xBF);
C_ASSERT(__builtin_offsetof(KTHREAD, ProcessPriority) == 0xC9);
C_ASSERT(__builtin_offsetof(KTHREAD, PriorityLimit) == 0xCA);
C_ASSERT(__builtin_offsetof(KTHREAD, ThreadListEntry) == 0x110);
C_ASSERT(__builtin_offsetof(KTHREAD, CreateTime) == 0x130);
C_ASSERT(__builtin_offsetof(KTHREAD, ExitStatus) == 0x140);
C_ASSERT(__builtin_offsetof(KTHREAD, UniqueThread) == 0x14C);
C_ASSERT(__builtin_offsetof(KTHREAD, StartAddress) == 0x150);
C_ASSERT(__builtin_offsetof(KTHREAD, DebugMonitorData) == 0x15C);
C_ASSERT(__builtin_offsetof(KTHREAD, LastWin32ErrorCode) == 0x160);
C_ASSERT(__builtin_offsetof(KTHREAD, CreateOptions) == 0x16C);
C_ASSERT(sizeof(KTHREAD) == 0x170);

/* Process object, up to the thread list. */
typedef struct _KPROCESS {
    /* Guards ThreadListHead. */
    KSPIN_LOCK ThreadListLock;
    /* Head of the list of KTHREAD.ThreadListEntry links. */
    LIST_ENTRY ThreadListHead;
} KPROCESS, *PKPROCESS;

C_ASSERT(__builtin_offsetof(KPROCESS, ThreadListHead) == 4);
C_ASSERT(sizeof(KPROCESS) == 12);

/* Times that the kernel updates on each clock tick. */
typedef struct _KTIME_STAMP_BUNDLE {
    ULONGLONG InterruptTime;
    ULONGLONG SystemTime;
    /* Milliseconds since boot. */
    ULONG TickCount;
    ULONG Reserved;
} KTIME_STAMP_BUNDLE, *PKTIME_STAMP_BUNDLE;

C_ASSERT(__builtin_offsetof(KTIME_STAMP_BUNDLE, TickCount) == 0x10);
C_ASSERT(sizeof(KTIME_STAMP_BUNDLE) == 0x18);

/* Special purpose registers of KeGetSpecialPurposeRegister and KeSetSpecialPurposeRegister. */
/* Data address breakpoint register. */
#define SPR_DABR          0x3F5
/* Performance monitor control: bit 1 freezes and bit 2 enables the counters. */
#define SPR_MONITOR_CONTROL 0x3F6
/* Performance monitor event selection. */
#define SPR_EVENT_SELECT  0x3FA

/* Performance monitor bus registers of KeGetPMWRegister and KeSetPMWRegister. */
#define PMW_NCU0     0x480
#define PMW_NCU1     0x580
#define PMW_NCU2     0x680
#define PMW_CIU      0x708
#define PMW_BIU      0xB50
#define PMW_L2_GROUP 0x310
#define PMW_L2       0x318
#define PMW_L2_ECC   0x860

/* Performance monitor registers of KeSetPRVRegister; values are in the high word. */
#define PRV_RUN              0x1C0
#define PRV_INTERVAL_CONTROL 0x1C8
#define PRV_TRIGGER          0x1D8
#define PRV_INTERVAL         0x1E0
#define PRV_INTERVAL_RELOAD  0x1E8
/* Value and control registers of counter Counter (0 to 15). */
#define PRV_COUNTER_VALUE(Counter)   (0x200 + (Counter) * 8)
#define PRV_COUNTER_CONTROL(Counter) (0x280 + (Counter) * 8)

/* CONTEXT is defined in rtl.h; DEBUG_MONITOR_DATA belongs to the debug monitor service. */
struct _CONTEXT;
struct _DEBUG_MONITOR_DATA;

XBOX360_EXTERN_C_END

#endif
