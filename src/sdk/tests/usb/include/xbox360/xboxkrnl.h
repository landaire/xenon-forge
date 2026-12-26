/* The imports that USB drivers use. simulation.cpp defines them. */

#ifndef XBOX360_XBOXKRNL_H
#define XBOX360_XBOXKRNL_H

#include <xbox360/base.h>

XBOX360_EXTERN_C_START

struct _USB_DEVICE_DESCRIPTOR;
struct _USB_ENDPOINT_DESCRIPTOR;
struct _USBD_ASYNC_REQUEST;
struct _USBD_ASYNC_TRANSFER;
struct _USBD_DEVICE_NODE;
struct _USBD_DRIVER_OBJECT;
struct _USBD_ENDPOINT;

#define DLL_PROCESS_DETACH 0
#define DLL_PROCESS_ATTACH 1

#define MM_SYSTEM_REGION 2
#define PAGE_READWRITE   0x04

BOOL DllMain(HANDLE Module, DWORD Reason, PVOID Reserved);

VOID DbgPrint(const char *Format, ...);
PVOID MmAllocatePhysicalMemory(LONG MemoryRegionType, SIZE_T NumberOfBytes, ULONG Protect);
VOID MmFreePhysicalMemory(LONG MemoryRegionType, PVOID BaseAddress);

VOID UsbdRegisterDriverObject(struct _USBD_DRIVER_OBJECT *DriverObject);
VOID UsbdAddDeviceComplete(struct _USBD_DEVICE_NODE *Device, NTSTATUS Status);
VOID UsbdRemoveDeviceComplete(struct _USBD_DEVICE_NODE *Device);
struct _USB_DEVICE_DESCRIPTOR *UsbdGetDeviceDescriptor(struct _USBD_DEVICE_NODE *Device);
struct _USB_ENDPOINT_DESCRIPTOR *UsbdGetEndpointDescriptor(struct _USBD_DEVICE_NODE *Device,
                                                           ULONG Index, ULONG TransferType,
                                                           ULONG Direction);
NTSTATUS UsbdOpenDefaultEndpoint(struct _USBD_DEVICE_NODE *Device, struct _USBD_ENDPOINT **Endpoint);
NTSTATUS UsbdOpenEndpoint(struct _USBD_DEVICE_NODE *Device, ULONG TransferType,
                          ULONG EndpointAddress, ULONG MaximumPacketSize, ULONG Interval,
                          struct _USBD_ENDPOINT **Endpoint);
VOID UsbdResetEndpoint(struct _USBD_DEVICE_NODE *Device, struct _USBD_ENDPOINT *Endpoint);
VOID UsbdQueueAsyncTransfer(struct _USBD_DEVICE_NODE *Device,
                            struct _USBD_ASYNC_TRANSFER *Request);
VOID UsbdQueueCloseDefaultEndpoint(struct _USBD_DEVICE_NODE *Device,
                                   struct _USBD_ASYNC_REQUEST *Request);
VOID UsbdQueueCloseEndpoint(struct _USBD_DEVICE_NODE *Device, struct _USBD_ASYNC_REQUEST *Request);

XBOX360_EXTERN_C_END

#endif
