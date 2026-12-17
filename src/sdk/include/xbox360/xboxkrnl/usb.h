/*
 * USB devices: controller radio and USB camera driver.
 */

#ifndef XBOX360_XBOXKRNL_USB_H
#define XBOX360_XBOXKRNL_USB_H

#include <xbox360/xboxkrnl/ntdef.h>

XBOX360_EXTERN_C_START

/* Completion routine of an asynchronous USB camera request. */
typedef VOID (*PXUSBCAM_COMPLETION_ROUTINE)(LONG Status, PVOID Context);

XBOX360_EXTERN_C_END

#endif
