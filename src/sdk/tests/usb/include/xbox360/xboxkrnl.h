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

#define EX_CREATE_FLAG_SYSTEM              0x00000002
#define EX_CREATE_FLAG_PRIORITY_CLASS_HIGH 0x00000020

typedef VOID (*PKSTART_ROUTINE)(PVOID StartContext);
typedef VOID (*PKSYSTEM_ROUTINE)(PKSTART_ROUTINE StartRoutine, PVOID StartContext);

typedef UCHAR KIRQL;
typedef SIZE_T KSPIN_LOCK, *PKSPIN_LOCK;

typedef enum _KPROCESS_TYPE {
    PROCESS_TYPE_SYSTEM = 2,
} KPROCESS_TYPE;

typedef enum _TIMER_TYPE {
    NotificationTimer = 0,
} TIMER_TYPE;

struct _KDPC;
typedef VOID (*PKDEFERRED_ROUTINE)(struct _KDPC *Dpc, PVOID DeferredContext, PVOID SystemArgument1,
                                   PVOID SystemArgument2);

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

typedef struct _KTIMER {
    struct {
        UCHAR Type;
        LONG SignalState;
    } Header;
    LIST_ENTRY TimerListEntry;
    PKDPC Dpc;
    LONG Period;
} KTIMER, *PKTIMER;

BOOL DllMain(HANDLE Module, DWORD Reason, PVOID Reserved);

VOID DbgPrint(const char *Format, ...);
PVOID MmAllocatePhysicalMemory(LONG MemoryRegionType, SIZE_T NumberOfBytes, ULONG Protect);
VOID MmFreePhysicalMemory(LONG MemoryRegionType, PVOID BaseAddress);

NTSTATUS ExCreateThread(HANDLE *ThreadHandle, SIZE_T StackSize, HANDLE *ThreadId,
                        PKSYSTEM_ROUTINE SystemRoutine, PKSTART_ROUTINE StartRoutine,
                        PVOID StartContext, ULONG CreationFlags);
NTSTATUS NtClose(HANDLE Handle);

VOID KeInitializeDpc(PKDPC Dpc, PKDEFERRED_ROUTINE DeferredRoutine, PVOID DeferredContext);
LOGICAL KeInsertQueueDpc(PKDPC Dpc, PVOID SystemArgument1, PVOID SystemArgument2);
VOID KeInitializeTimerEx(PKTIMER Timer, TIMER_TYPE Type, KPROCESS_TYPE ProcessType);
BOOLEAN KeSetTimerEx(PKTIMER Timer, LONGLONG DueTime, LONG Period, PKDPC Dpc);
BOOLEAN KeCancelTimer(PKTIMER Timer);
ULONGLONG KeQueryInterruptTime(VOID);
KIRQL KfAcquireSpinLock(PKSPIN_LOCK SpinLock);
VOID KfReleaseSpinLock(PKSPIN_LOCK SpinLock, KIRQL OldIrql);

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
