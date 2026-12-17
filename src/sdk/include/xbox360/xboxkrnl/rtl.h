/*
 * Run-time library (Rtl): critical sections, singly linked lists, thread
 * contexts, image headers, debug output and formatting.
 */

#ifndef XBOX360_XBOXKRNL_RTL_H
#define XBOX360_XBOXKRNL_RTL_H

#include <xbox360/base.h>
#include <xbox360/xboxkrnl/ntdef.h>
#include <xbox360/xboxkrnl/ke.h>

XBOX360_EXTERN_C_START

/* Register groups of a CONTEXT that hold values (ContextFlags). */
/* MSR, IAR, LR and CTR. */
#define CONTEXT_CONTROL        0x00000001
/* FPR and FPSCR. */
#define CONTEXT_FLOATING_POINT 0x00000002
/* GPR, CR and XER. */
#define CONTEXT_INTEGER        0x00000004
/* VR and VSCR. */
#define CONTEXT_VECTOR         0x00000010
/* Every register group, as RtlCaptureContext requests. */
#define CONTEXT_FULL (CONTEXT_CONTROL | CONTEXT_FLOATING_POINT | CONTEXT_INTEGER | CONTEXT_VECTOR)

/* The registers of a thread. The vector registers need 16-byte alignment. */
typedef struct DECLSPEC_ALIGN(16) _CONTEXT {
    ULONG ContextFlags;
    ULONG Msr;
    ULONG Iar;
    ULONG Lr;
    ULONGLONG Ctr;
    ULONGLONG Gpr[32];
    ULONG Cr;
    ULONG Xer;
    /* Floating point values as IEEE bits. */
    ULONGLONG Fpscr;
    ULONGLONG Fpr[32];
    ULONG UserModeState;
    ULONG Reserved1;
    ULONG Vscr[4];
    ULONG Vr[128][4];
} CONTEXT, *PCONTEXT;

C_ASSERT(__builtin_offsetof(CONTEXT, Ctr) == 0x10);
C_ASSERT(__builtin_offsetof(CONTEXT, Gpr) == 0x18);
C_ASSERT(__builtin_offsetof(CONTEXT, Cr) == 0x118);
C_ASSERT(__builtin_offsetof(CONTEXT, Fpscr) == 0x120);
C_ASSERT(__builtin_offsetof(CONTEXT, Fpr) == 0x128);
C_ASSERT(__builtin_offsetof(CONTEXT, Vscr) == 0x230);
C_ASSERT(__builtin_offsetof(CONTEXT, Vr) == 0x240);
C_ASSERT(sizeof(CONTEXT) == 0xA40);

/*
 * Critical section: a synchronization event that waiters block on, with the
 * spin count in the second byte of the event header, and the ownership
 * state. LockCount is -1 when the section is free.
 */
typedef struct _RTL_CRITICAL_SECTION {
    union {
        KEVENT Event;
        struct {
            UCHAR Type;
            UCHAR SpinCount;
        } Synchronization;
    };
    /* Count of entries minus one. */
    LONG LockCount;
    /* Count of recursive entries of the owner. */
    LONG RecursionCount;
    /* Thread that owns the section, or NULL. */
    struct _KTHREAD *OwningThread;
} RTL_CRITICAL_SECTION, *PRTL_CRITICAL_SECTION;

C_ASSERT(__builtin_offsetof(RTL_CRITICAL_SECTION, LockCount) == 0x10);
C_ASSERT(__builtin_offsetof(RTL_CRITICAL_SECTION, RecursionCount) == 0x14);
C_ASSERT(__builtin_offsetof(RTL_CRITICAL_SECTION, OwningThread) == 0x18);
C_ASSERT(sizeof(RTL_CRITICAL_SECTION) == 0x1C);

/*
 * Head of a sequenced singly linked list: Next in the high word, Depth and
 * Sequence in the low word, updated as one doubleword.
 */
typedef union _SLIST_HEADER {
    ULONGLONG Alignment;
    struct {
        SINGLE_LIST_ENTRY Next;
        USHORT Depth;
        USHORT Sequence;
    };
} SLIST_HEADER, *PSLIST_HEADER;

C_ASSERT(sizeof(SLIST_HEADER) == 8);

/*
 * PE image headers. Image files are little-endian: multibyte fields hold
 * the stored bytes and must be byte-swapped on read.
 */

/* IMAGE_FILE_HEADER.Characteristics */
#define IMAGE_FILE_DLL 0x2000

typedef struct _IMAGE_FILE_HEADER {
    USHORT Machine;
    USHORT NumberOfSections;
    ULONG TimeDateStamp;
    ULONG PointerToSymbolTable;
    ULONG NumberOfSymbols;
    USHORT SizeOfOptionalHeader;
    USHORT Characteristics;
} IMAGE_FILE_HEADER, *PIMAGE_FILE_HEADER;

C_ASSERT(sizeof(IMAGE_FILE_HEADER) == 20);

typedef struct _IMAGE_DATA_DIRECTORY {
    ULONG VirtualAddress;
    ULONG Size;
} IMAGE_DATA_DIRECTORY, *PIMAGE_DATA_DIRECTORY;

C_ASSERT(sizeof(IMAGE_DATA_DIRECTORY) == 8);

#define IMAGE_NUMBEROF_DIRECTORY_ENTRIES 16

typedef struct _IMAGE_OPTIONAL_HEADER {
    USHORT Magic;
    UCHAR MajorLinkerVersion;
    UCHAR MinorLinkerVersion;
    ULONG SizeOfCode;
    ULONG SizeOfInitializedData;
    ULONG SizeOfUninitializedData;
    ULONG AddressOfEntryPoint;
    ULONG BaseOfCode;
    ULONG BaseOfData;
    ULONG ImageBase;
    ULONG SectionAlignment;
    ULONG FileAlignment;
    USHORT MajorOperatingSystemVersion;
    USHORT MinorOperatingSystemVersion;
    USHORT MajorImageVersion;
    USHORT MinorImageVersion;
    USHORT MajorSubsystemVersion;
    USHORT MinorSubsystemVersion;
    ULONG Win32VersionValue;
    ULONG SizeOfImage;
    ULONG SizeOfHeaders;
    ULONG CheckSum;
    USHORT Subsystem;
    USHORT DllCharacteristics;
    ULONG SizeOfStackReserve;
    ULONG SizeOfStackCommit;
    ULONG SizeOfHeapReserve;
    ULONG SizeOfHeapCommit;
    ULONG LoaderFlags;
    ULONG NumberOfRvaAndSizes;
    IMAGE_DATA_DIRECTORY DataDirectory[IMAGE_NUMBEROF_DIRECTORY_ENTRIES];
} IMAGE_OPTIONAL_HEADER, *PIMAGE_OPTIONAL_HEADER;

C_ASSERT(__builtin_offsetof(IMAGE_OPTIONAL_HEADER, SizeOfImage) == 56);
C_ASSERT(__builtin_offsetof(IMAGE_OPTIONAL_HEADER, CheckSum) == 64);
C_ASSERT(sizeof(IMAGE_OPTIONAL_HEADER) == 224);

/* NT headers, as RtlImageNtHeader returns them. The section table follows the optional header. */
typedef struct _IMAGE_NT_HEADERS {
    ULONG Signature;
    IMAGE_FILE_HEADER FileHeader;
    IMAGE_OPTIONAL_HEADER OptionalHeader;
} IMAGE_NT_HEADERS, *PIMAGE_NT_HEADERS;

C_ASSERT(__builtin_offsetof(IMAGE_NT_HEADERS, OptionalHeader) == 24);
C_ASSERT(sizeof(IMAGE_NT_HEADERS) == 248);

#define IMAGE_SIZEOF_SHORT_NAME 8

typedef struct _IMAGE_SECTION_HEADER {
    /* The name, padded with NULs. A name of eight bytes has no NUL. */
    UCHAR Name[IMAGE_SIZEOF_SHORT_NAME];
    ULONG VirtualSize;
    /* Offset of the section from the image base. */
    ULONG VirtualAddress;
    ULONG SizeOfRawData;
    ULONG PointerToRawData;
    ULONG PointerToRelocations;
    ULONG PointerToLinenumbers;
    USHORT NumberOfRelocations;
    USHORT NumberOfLinenumbers;
    ULONG Characteristics;
} IMAGE_SECTION_HEADER, *PIMAGE_SECTION_HEADER;

C_ASSERT(sizeof(IMAGE_SECTION_HEADER) == 40);

/* IMAGE_DEBUG_DIRECTORY.Type */
#define IMAGE_DEBUG_TYPE_CODEVIEW 2

/* One entry of the debug data directory. */
typedef struct _IMAGE_DEBUG_DIRECTORY {
    ULONG Characteristics;
    ULONG TimeDateStamp;
    USHORT MajorVersion;
    USHORT MinorVersion;
    ULONG Type;
    ULONG SizeOfData;
    /* Offset of the debug data from the image base. */
    ULONG AddressOfRawData;
    ULONG PointerToRawData;
} IMAGE_DEBUG_DIRECTORY, *PIMAGE_DEBUG_DIRECTORY;

C_ASSERT(__builtin_offsetof(IMAGE_DEBUG_DIRECTORY, AddressOfRawData) == 20);
C_ASSERT(sizeof(IMAGE_DEBUG_DIRECTORY) == 28);

/* Index of a PE data directory. */
typedef enum _IMAGE_DIRECTORY_ENTRY {
    /* The function table (.pdata). */
    IMAGE_DIRECTORY_ENTRY_EXCEPTION = 3,
    IMAGE_DIRECTORY_ENTRY_DEBUG = 6,
} IMAGE_DIRECTORY_ENTRY;

/* ExceptionFlags of EXCEPTION_RECORD. */
#define EXCEPTION_NONCONTINUABLE  0x01
#define EXCEPTION_UNWINDING       0x02
#define EXCEPTION_EXIT_UNWIND     0x04
#define EXCEPTION_TARGET_UNWIND   0x20
#define EXCEPTION_COLLIDED_UNWIND 0x40
#define EXCEPTION_UNWIND \
    (EXCEPTION_UNWINDING | EXCEPTION_EXIT_UNWIND | EXCEPTION_TARGET_UNWIND | EXCEPTION_COLLIDED_UNWIND)

#define EXCEPTION_MAXIMUM_PARAMETERS 15

/* An exception: its status code, flags and the address that raised it. */
typedef struct _EXCEPTION_RECORD {
    NTSTATUS ExceptionCode;
    ULONG ExceptionFlags;
    struct _EXCEPTION_RECORD *ExceptionRecord;
    PVOID ExceptionAddress;
    ULONG NumberParameters;
    ULONG_PTR ExceptionInformation[EXCEPTION_MAXIMUM_PARAMETERS];
} EXCEPTION_RECORD, *PEXCEPTION_RECORD;

C_ASSERT(sizeof(EXCEPTION_RECORD) == 80);

typedef struct _EXCEPTION_POINTERS {
    PEXCEPTION_RECORD ExceptionRecord;
    PCONTEXT ContextRecord;
} EXCEPTION_POINTERS, *PEXCEPTION_POINTERS;

/* Results of an exception filter. */
#define EXCEPTION_EXECUTE_HANDLER    1
#define EXCEPTION_CONTINUE_SEARCH    0
#define EXCEPTION_CONTINUE_EXECUTION (-1)

/* Values that a language handler returns to the exception dispatcher. */
typedef enum _EXCEPTION_DISPOSITION {
    ExceptionContinueExecution = 0,
    ExceptionContinueSearch = 1,
    ExceptionNestedException = 2,
    ExceptionCollidedUnwind = 3,
} EXCEPTION_DISPOSITION;

/*
 * Function table entry of the exception directory. Lengths count
 * instructions. A function of type 3 has a language handler: the word 8
 * bytes before the function is the handler and the word 4 bytes before it
 * the handler's data.
 */
typedef struct _RUNTIME_FUNCTION {
    ULONG BeginAddress;
    ULONG FunctionType : 2;
    ULONG FunctionLength : 22;
    ULONG PrologLength : 8;
} RUNTIME_FUNCTION, *PRUNTIME_FUNCTION;

C_ASSERT(sizeof(RUNTIME_FUNCTION) == 8);

/* What the exception dispatcher passes to a language handler about a frame. */
typedef struct _DISPATCHER_CONTEXT {
    ULONG_PTR ControlPc;
    PRUNTIME_FUNCTION FunctionEntry;
    ULONG_PTR EstablisherFrame;
    PCONTEXT ContextRecord;
} DISPATCHER_CONTEXT, *PDISPATCHER_CONTEXT;

C_ASSERT(sizeof(DISPATCHER_CONTEXT) == 16);

/*
 * Scope table of a function with structured exception handling, the handler
 * data of __C_specific_handler, innermost scope first. JumpTarget is 0 for a
 * termination handler.
 */
typedef struct _SCOPE_TABLE {
    ULONG Count;
    struct {
        ULONG BeginAddress;
        ULONG EndAddress;
        ULONG HandlerAddress;
        ULONG JumpTarget;
    } ScopeRecord[1];
} SCOPE_TABLE, *PSCOPE_TABLE;

/*
 * __try and __except: clang provides them with -fms-extensions or
 * -fborland-extensions for the ILP32 target, and the title runtime
 * (src/sdk/crt/seh.c) their language handler. A guarded block catches the
 * exceptions of the functions that it calls, not those of its own
 * instructions.
 */
#if defined(__clang__) && __has_builtin(__exception_code)
#define GetExceptionCode()        ((NTSTATUS)__exception_code())
#define GetExceptionInformation() ((PEXCEPTION_POINTERS)__exception_info())
#endif

XBOX360_EXTERN_C_END

#endif
