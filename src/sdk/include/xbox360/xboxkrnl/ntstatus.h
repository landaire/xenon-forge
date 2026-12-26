/*
 * Status codes that a module returns to the kernel or tells apart. NT_SUCCESS
 * tests any status for success.
 */

#ifndef XBOX360_XBOXKRNL_NTSTATUS_H
#define XBOX360_XBOXKRNL_NTSTATUS_H

#include <xbox360/base.h>

#define STATUS_SUCCESS                ((NTSTATUS)0x00000000)
#define STATUS_UNSUCCESSFUL           ((NTSTATUS)0xC0000001)
#define STATUS_INVALID_PARAMETER      ((NTSTATUS)0xC000000D)
#define STATUS_BUFFER_TOO_SMALL       ((NTSTATUS)0xC0000023)
#define STATUS_INSUFFICIENT_RESOURCES ((NTSTATUS)0xC000009A)
#define STATUS_CANCELLED              ((NTSTATUS)0xC0000120)

#endif
