/*
 * USB interface drivers: device nodes, descriptors, transfers and the driver
 * object of UsbdRegisterDriverObject.
 *
 * The kernel calls every routine of a driver at DISPATCH_LEVEL on hardware
 * thread 2, one at a time. A routine whose address it gets needs
 * XBOX360_CALLBACK, and the fields for them take it from XBOX360_ENTRY or
 * XBOX360_SET_ENTRY (<xbox360/callback.h>).
 */

#ifndef XBOX360_XBOXKRNL_USBD_H
#define XBOX360_XBOXKRNL_USBD_H

#include <xbox360/callback.h>
#include <xbox360/xboxkrnl/ntdef.h>
#include <xbox360/xboxkrnl/ntstatus.h>

XBOX360_EXTERN_C_START

/* A 16-bit field of a descriptor or a setup packet, in either direction. USB is little-endian. */
#define USB_FIELD16(Field) ((USHORT)__builtin_bswap16(Field))

/* The descriptors of a device, as the USB specification defines them. */
#pragma pack(push, 1)

typedef struct _USB_DEVICE_DESCRIPTOR {
    UCHAR bLength;
    UCHAR bDescriptorType;
    USHORT bcdUSB;
    UCHAR bDeviceClass;
    UCHAR bDeviceSubClass;
    UCHAR bDeviceProtocol;
    UCHAR bMaxPacketSize0;
    USHORT idVendor;
    USHORT idProduct;
    USHORT bcdDevice;
    UCHAR iManufacturer;
    UCHAR iProduct;
    UCHAR iSerialNumber;
    UCHAR bNumConfigurations;
} USB_DEVICE_DESCRIPTOR, *PUSB_DEVICE_DESCRIPTOR;

typedef struct _USB_CONFIGURATION_DESCRIPTOR {
    UCHAR bLength;
    UCHAR bDescriptorType;
    USHORT wTotalLength;
    UCHAR bNumInterfaces;
    UCHAR bConfigurationValue;
    UCHAR iConfiguration;
    UCHAR bmAttributes;
    UCHAR MaxPower;
} USB_CONFIGURATION_DESCRIPTOR, *PUSB_CONFIGURATION_DESCRIPTOR;

typedef struct _USB_INTERFACE_DESCRIPTOR {
    UCHAR bLength;
    UCHAR bDescriptorType;
    UCHAR bInterfaceNumber;
    UCHAR bAlternateSetting;
    UCHAR bNumEndpoints;
    UCHAR bInterfaceClass;
    UCHAR bInterfaceSubClass;
    UCHAR bInterfaceProtocol;
    UCHAR iInterface;
} USB_INTERFACE_DESCRIPTOR, *PUSB_INTERFACE_DESCRIPTOR;

typedef struct _USB_ENDPOINT_DESCRIPTOR {
    UCHAR bLength;
    UCHAR bDescriptorType;
    UCHAR bEndpointAddress;
    UCHAR bmAttributes;
    USHORT wMaxPacketSize; /* the size in the low 11 bits */
    UCHAR bInterval;
} USB_ENDPOINT_DESCRIPTOR, *PUSB_ENDPOINT_DESCRIPTOR;

/* Sent as it is: the 16-bit fields are little-endian (USB_FIELD16). */
typedef struct _USB_CONTROL_SETUP_PACKET {
    UCHAR RequestType;
    UCHAR Request;
    USHORT Value;
    USHORT Index;
    USHORT Length;
} USB_CONTROL_SETUP_PACKET, *PUSB_CONTROL_SETUP_PACKET;

#pragma pack(pop)

C_ASSERT(sizeof(USB_DEVICE_DESCRIPTOR) == 0x12);
C_ASSERT(sizeof(USB_CONFIGURATION_DESCRIPTOR) == 9);
C_ASSERT(sizeof(USB_INTERFACE_DESCRIPTOR) == 9);
C_ASSERT(sizeof(USB_ENDPOINT_DESCRIPTOR) == 7);
C_ASSERT(sizeof(USB_CONTROL_SETUP_PACKET) == 8);

/* Transfer types and directions of UsbdGetEndpointDescriptor and UsbdOpenEndpoint. */
#define USB_ENDPOINT_TRANSFER_TYPE_BULK      2
#define USB_ENDPOINT_TRANSFER_TYPE_INTERRUPT 3
#define USB_ENDPOINT_DIRECTION_OUT           0
#define USB_ENDPOINT_DIRECTION_IN            1

/*
 * A device, or one interface of it. The kernel owns it; DeviceExtension is
 * for the driver, from its AddDevice routine until UsbdRemoveDeviceComplete.
 */
typedef struct _USBD_DEVICE_NODE {
    PVOID DeviceExtension;
    ULONG Reserved[3];
} USBD_DEVICE_NODE, *PUSBD_DEVICE_NODE;

C_ASSERT(sizeof(USBD_DEVICE_NODE) == 0x10);

/* What UsbdGetDeviceSpeed returns. */
#define USBD_DEVICE_SPEED_FULL 0
#define USBD_DEVICE_SPEED_LOW  1
#define USBD_DEVICE_SPEED_HIGH 2

/* An open endpoint. */
typedef struct _USBD_ENDPOINT USBD_ENDPOINT, *PUSBD_ENDPOINT;

struct _USBD_ASYNC_REQUEST;
struct _USBD_ASYNC_TRANSFER;

XBOX360_ENTRY_TYPE(USBD_CLOSE_ENDPOINT_ENTRY, VOID, struct _USBD_ASYNC_REQUEST *Request,
                   NTSTATUS Status);
XBOX360_ENTRY_TYPE(USBD_ASYNC_TRANSFER_ENTRY, VOID, struct _USBD_ASYNC_TRANSFER *Request,
                   NTSTATUS Status);

/* A request of UsbdQueueCloseEndpoint. The kernel owns it until its completion routine runs. */
typedef struct _USBD_ASYNC_REQUEST {
    PVOID CompletionContext;
    USBD_CLOSE_ENDPOINT_ENTRY CompletionRoutine;
    PUSBD_ENDPOINT EndpointHandle;
    ULONG Reserved[2];
} USBD_ASYNC_REQUEST, *PUSBD_ASYNC_REQUEST;

C_ASSERT(__builtin_offsetof(USBD_ASYNC_REQUEST, EndpointHandle) == 8);
C_ASSERT(sizeof(USBD_ASYNC_REQUEST) == 0x14);

/*
 * A transfer of UsbdQueueAsyncTransfer. The kernel owns it until its
 * completion routine runs. The controller transfers directly to
 * TransferBuffer, which must be memory of MmAllocatePhysicalMemory: it cannot
 * reach the pages of a module.
 */
typedef struct _USBD_ASYNC_TRANSFER {
    PVOID CompletionContext;
    USBD_ASYNC_TRANSFER_ENTRY CompletionRoutine;
    PUSBD_ENDPOINT EndpointHandle;
    PVOID Reserved0C;
    UCHAR AllowShortTransfer; /* TRUE: less data than TransferLength is no error */
    UCHAR Reserved11[3];
    PVOID TransferBuffer;
    ULONG TransferLength;
    ULONG TransferLengthCompleted;
} USBD_ASYNC_TRANSFER, *PUSBD_ASYNC_TRANSFER;

C_ASSERT(__builtin_offsetof(USBD_ASYNC_TRANSFER, EndpointHandle) == 8);
C_ASSERT(__builtin_offsetof(USBD_ASYNC_TRANSFER, AllowShortTransfer) == 0x10);
C_ASSERT(__builtin_offsetof(USBD_ASYNC_TRANSFER, TransferBuffer) == 0x14);
C_ASSERT(sizeof(USBD_ASYNC_TRANSFER) == 0x20);

/* A transfer on the endpoint of UsbdOpenDefaultEndpoint. */
typedef struct _USBD_CONTROL_TRANSFER {
    USBD_ASYNC_TRANSFER Transfer;
    USB_CONTROL_SETUP_PACKET SetupPacket;
} USBD_CONTROL_TRANSFER, *PUSBD_CONTROL_TRANSFER;

C_ASSERT(__builtin_offsetof(USBD_CONTROL_TRANSFER, SetupPacket) == 0x20);
C_ASSERT(sizeof(USBD_CONTROL_TRANSFER) == 0x28);

struct _USBD_DRIVER_OBJECT;

/* Serves the device, and calls UsbdAddDeviceComplete with the result. */
XBOX360_ENTRY_TYPE(USBD_ADD_DEVICE_ENTRY, VOID, PUSBD_DEVICE_NODE Device);
/* Ends its work with the device, and calls UsbdRemoveDeviceComplete when it is done. */
XBOX360_ENTRY_TYPE(USBD_REMOVE_DEVICE_ENTRY, VOID, PUSBD_DEVICE_NODE Device);
/*
 * TRUE claims the interface: the kernel calls AddDevice for it next. The
 * kernel also asks for devices without an interface (InterfaceDescriptor NULL).
 */
XBOX360_ENTRY_TYPE(USBD_SUPPORTS_DEVICE_ENTRY, LOGICAL,
                   PUSB_INTERFACE_DESCRIPTOR InterfaceDescriptor,
                   PUSB_DEVICE_DESCRIPTOR DeviceDescriptor,
                   struct _USBD_DRIVER_OBJECT *DriverObject);

/* Reasons of USBD_EVENT_NOTIFY_ENTRY. */
#define USBD_DEVICE_NOTIFICATION_ADD    1
#define USBD_DEVICE_NOTIFICATION_REMOVE 2

/*
 * Follows AddDevice, with the configuration descriptor in Context, and
 * RemoveDevice, with the device extension.
 */
XBOX360_ENTRY_TYPE(USBD_EVENT_NOTIFY_ENTRY, VOID, PUSBD_DEVICE_NODE Device, ULONG Reason,
                   PVOID Context);

/*
 * A driver of UsbdRegisterDriverObject, zero in the fields it does not use.
 * The kernel asks the registered drivers for each interface before its own.
 */
typedef struct _USBD_DRIVER_OBJECT {
    LIST_ENTRY ListEntry; /* the kernel's; zero before the driver is registered */
    ULONG Characteristics;
    USBD_ADD_DEVICE_ENTRY AddDevice;
    USBD_REMOVE_DEVICE_ENTRY RemoveDevice;
    USBD_SUPPORTS_DEVICE_ENTRY SupportsDevice;
    USBD_EVENT_NOTIFY_ENTRY EventNotify; /* or empty */
} USBD_DRIVER_OBJECT, *PUSBD_DRIVER_OBJECT;

C_ASSERT(__builtin_offsetof(USBD_DRIVER_OBJECT, AddDevice) == 0x0C);
C_ASSERT(__builtin_offsetof(USBD_DRIVER_OBJECT, RemoveDevice) == 0x10);
C_ASSERT(__builtin_offsetof(USBD_DRIVER_OBJECT, SupportsDevice) == 0x14);
C_ASSERT(sizeof(USBD_DRIVER_OBJECT) == 0x1C);

struct _USBD_TIMER;

XBOX360_ENTRY_TYPE(USBD_TIMER_ENTRY, VOID, struct _USBD_TIMER *Timer);

/* A timer of UsbdSetTimer. Its routine runs like the routines of a driver. */
typedef struct _USBD_TIMER {
    PVOID TriggerContext;
    USBD_TIMER_ENTRY TriggerRoutine;
    LIST_ENTRY ListEntry; /* the kernel's */
    ULONGLONG DueTime;    /* the kernel's */
} USBD_TIMER, *PUSBD_TIMER;

C_ASSERT(__builtin_offsetof(USBD_TIMER, DueTime) == 0x10);
C_ASSERT(sizeof(USBD_TIMER) == 0x18);

XBOX360_EXTERN_C_END

#endif
