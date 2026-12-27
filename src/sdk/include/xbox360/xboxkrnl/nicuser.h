/*
 * Users and devices of the NIC driver: Ethernet frames beside the system's own
 * network stack (NicAttach, NicXmit), and wireless adapters (NicRegisterDevice).
 *
 * The NIC driver starts after the USB driver. Before that its lists are not
 * initialized, so NicAttach and NicRegisterDevice must not be called while the
 * modules that need only the kernel load.
 */

#ifndef XBOX360_XBOXKRNL_NICUSER_H
#define XBOX360_XBOXKRNL_NICUSER_H

#include <xbox360/callback.h>
#include <xbox360/xboxkrnl/nic.h>
#include <xbox360/xboxkrnl/ntdef.h>

XBOX360_EXTERN_C_START

/* An Ethernet frame without its check sequence: at most this long, and a received one at least 42. */
#define NIC_FRAME_LENGTH_MAX 1514

#define NIC_ADDRESS_LENGTH 6

/* Link state of NicGetLinkState and of an adapter. */
#define NIC_LINK_STATE_ACTIVE      0x00000001
#define NIC_LINK_STATE_100MBPS     0x00000002
#define NIC_LINK_STATE_10MBPS      0x00000004
#define NIC_LINK_STATE_FULL_DUPLEX 0x00000008
#define NIC_LINK_STATE_HALF_DUPLEX 0x00000010
#define NIC_LINK_STATE_WIRELESS    0x00000020
/* The link is no longer in negotiation. The network stack waits for it. */
#define NIC_LINK_STATE_VALID       0x00010000

/* Options of NicGetOpt and NicSetOpt, each a ULONG. */
#define NIC_OPTION_RECV_FILTER 0x2731
#define NIC_OPTION_DEVICES     0x2733

/* RecvFilter: a frame of class `Class` (NIC_FRAME_CLASS) reaches the user. */
#define NIC_RECV_FILTER(Class) (1u << (Class))

/*
 * What a user gives NicAttach. All three routines are needed. They run at
 * DISPATCH_LEVEL on hardware thread 2; XmitCompleteRoutine can also run inside
 * NicXmit, on the thread and at the IRQL of its caller.
 */
struct NIC_ATTACH_INFO {
    ULONG Devices; /* NIC_DEVICE_* */
    ULONG RecvFilter;
    PVOID Context;
    /*
     * A frame for the length of the call. All users get the same buffer, in the
     * order in which they attached, so do not write to it. Device is the
     * NIC_DEVICE_* bit of the device that received it.
     */
    VOID (*RecvRoutine)(PVOID Context, PUCHAR Frame, ULONG Length, ULONG Device,
                        NIC_FRAME_CLASS Class);
    /* The frame that was sent with UserData belongs to the user again. It may not have been sent. */
    VOID (*XmitCompleteRoutine)(PVOID Context, PVOID UserData);
    /* NicGetLinkState may have a new answer. */
    VOID (*LinkChangeRoutine)(PVOID Context);
    PVOID Reserved;
};

C_ASSERT(sizeof(struct NIC_ATTACH_INFO) == 0x1C);

/*
 * The part of a user that a wireless adapter sees. The adapter calls
 * Info->XmitCompleteRoutine(Info->Context, UserData) for each frame.
 */
typedef struct _OMNI_NIC_USER {
    LIST_ENTRY Reserved0;
    const struct NIC_ATTACH_INFO *Info;
    ULONG ReservedC;
} OMNI_NIC_USER, *POMNI_NIC_USER;

C_ASSERT(sizeof(OMNI_NIC_USER) == 0x10);

struct _WIRELESS_NIC_DEVICE;

/*
 * The routines of a wireless adapter, all of them needed.
 *
 * The kernel calls SetUnicastAddress, UpdateMcastMembership and then Attach,
 * whose Info has the routines that take received frames and changes of the
 * link. After Detach and Finalize it is done with the device.
 *
 * Xmit reports every frame as done, also one that was not sent, twice: to
 * User->Info->XmitCompleteRoutine and to the XmitCompleteRoutine of Attach.
 * The kernel waits for all of them before it lets the device go.
 *
 * GetLinkState returns NIC_LINK_STATE_WIRELESS with the other bits. DoGetOpt
 * and DoSetOpt serve the network settings. For an option that they do not
 * know they set *NotHandled to TRUE and return STATUS_NOT_SUPPORTED.
 */
typedef struct _WIRELESS_NIC_SERVICES {
    VOID (*SetUnicastAddress)(UCHAR *Address);
    VOID (*Attach)(struct _WIRELESS_NIC_DEVICE *Device, const struct NIC_ATTACH_INFO *Info);
    VOID (*Detach)(struct _WIRELESS_NIC_DEVICE *Device);
    VOID (*FlushXmitQueue)(OMNI_NIC_USER *User);
    VOID (*Xmit)(OMNI_NIC_USER *User, ULONG Priority, UCHAR *Frame, ULONG Length, PVOID UserData);
    NTSTATUS (*UpdateMcastMembership)(UCHAR *Addresses, ULONG Length);
    NTSTATUS (*DoGetOpt)(OMNI_NIC_USER *User, ULONG Option, PUCHAR Buffer, PULONG Length,
                         PULONG NotHandled);
    NTSTATUS (*DoSetOpt)(OMNI_NIC_USER *User, ULONG Option, UCHAR *Buffer, ULONG Length,
                         PULONG NotHandled);
    ULONG (*GetLinkState)(VOID);
    VOID (*AddInternalStats)(PNIC_STATS Stats);
    ULONG (*Exclusive)(VOID);
    VOID (*UpdateUserRecvFilter)(OMNI_NIC_USER *User, ULONG RecvFilter);
    VOID (*PrepareToQuiesce)(VOID);
    VOID (*Finalize)(struct _WIRELESS_NIC_DEVICE *Device);
} WIRELESS_NIC_SERVICES, *PWIRELESS_NIC_SERVICES;

C_ASSERT(sizeof(WIRELESS_NIC_SERVICES) == 0x38);

/* The device of NicRegisterDevice(NIC_DEVICE_WIRELESS, Device). */
typedef struct _WIRELESS_NIC_DEVICE {
    LIST_ENTRY Link; /* the kernel's; zero before the device is registered */
    ULONG Type;      /* its rank among the adapters: 2 before 0x40000002, 1, 0x80000004 and others */
    const WIRELESS_NIC_SERVICES *Services;
} WIRELESS_NIC_DEVICE, *PWIRELESS_NIC_DEVICE;

C_ASSERT(sizeof(WIRELESS_NIC_DEVICE) == 0x10);

XBOX360_EXTERN_C_END

#endif
