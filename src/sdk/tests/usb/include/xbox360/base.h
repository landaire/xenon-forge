/*
 * The types of <xbox360/base.h> for drivers that run on the host, where a
 * pointer may have 64 bits: C_ASSERT of a console layout checks nothing.
 */

#ifndef XBOX360_BASE_H
#define XBOX360_BASE_H

#ifdef __cplusplus
#define XBOX360_EXTERN_C_START extern "C" {
#define XBOX360_EXTERN_C_END   }
#define C_ASSERT(Expression)   static_assert(true, "")
#else
#define XBOX360_EXTERN_C_START
#define XBOX360_EXTERN_C_END
#define C_ASSERT(Expression) _Static_assert(1, "")
#endif

typedef void VOID, *PVOID;
typedef unsigned char UCHAR, *PUCHAR, BOOLEAN;
typedef unsigned short USHORT, *PUSHORT;
typedef short SHORT;
typedef int LONG, BOOL, NTSTATUS;
typedef unsigned int ULONG, DWORD, LOGICAL;
typedef long long LONGLONG;
typedef unsigned long long ULONGLONG;
typedef __SIZE_TYPE__ SIZE_T;
typedef PVOID HANDLE;

typedef struct _LIST_ENTRY {
    struct _LIST_ENTRY *Flink;
    struct _LIST_ENTRY *Blink;
} LIST_ENTRY;

#define TRUE  1
#define FALSE 0
#ifndef NULL
#ifdef __cplusplus
#define NULL 0
#else
#define NULL ((void *)0)
#endif
#endif

#define NT_SUCCESS(Status) ((NTSTATUS)(Status) >= 0)

#endif
