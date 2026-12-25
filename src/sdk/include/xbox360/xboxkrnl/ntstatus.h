/*
 * Status codes that a module returns to the kernel or tells apart. NT_SUCCESS
 * tests any status for success.
 */

#ifndef XBOX360_XBOXKRNL_NTSTATUS_H
#define XBOX360_XBOXKRNL_NTSTATUS_H

#include <xbox360/base.h>

#define STATUS_SUCCESS      ((NTSTATUS)0x00000000)
#define STATUS_UNSUCCESSFUL ((NTSTATUS)0xC0000001)

#endif
