/*
 * USB drivers in C++.
 *
 * A driver is a class with these members. XBOX360_USB_DRIVER(Class) at file
 * scope defines its entries for the kernel, and XBOX360_MODULE(Class) the
 * entry point of the module, which registers it.
 *
 *     static constexpr usb::Limits kLimits = {.Devices = 4};
 *     struct Device;     // what the driver keeps of one device
 *     // The last step before the registration that can fail. Module is for XexGetModuleSection.
 *     NTSTATUS Load(HANDLE Module);
 *     bool Supports(const usb::DeviceDescriptor &, const usb::InterfaceDescriptor &);
 *     void Add(usb::Offer<Class> &);
 *     void Completed(usb::Connection<Class> &, usb::Transfer<Class>, NTSTATUS);
 *     void Expired(usb::Connection<Class> &, usb::TimerId); // with Limits::Timers
 *
 * All but Load, and the destructor of Device, run at DISPATCH_LEVEL on
 * hardware thread 2, one at a time, and must not wait.
 *
 * The kernel and the controller write to blocks that lie in the module for
 * good. An Endpoint or a Transfer is a handle to a block, which can be moved
 * but not copied. A transfer that runs has no handle until Completed gets it
 * back, so nothing can touch its buffer in between. A destructor never waits:
 * that of an endpoint starts the close, and the block is free again when the
 * kernel has closed the endpoint. A handle that was moved from is empty: it
 * tests false, has no data, and nothing runs on it or with it.
 *
 * A handle has the type of its driver, so those of two drivers in a module do
 * not mix. The kernel gives a transfer back to the driver that it belongs to,
 * and only that one knows the device and the buffer.
 *
 * Other threads must not call any of this. <xbox360/driver/usb_threads.hpp> has
 * what they give a device.
 *
 * When a device is removed, its endpoints are closed, then its Device object
 * is destroyed, then the kernel gets the device back. Completed and Expired do
 * not run for it any more.
 */

#ifndef XBOX360_DRIVER_USB_HPP
#define XBOX360_DRIVER_USB_HPP

#include <xbox360/driver/module.hpp>
#include <xbox360/xboxkrnl/usbd.h>

namespace xbox360::usb {

/* How many blocks a driver has. Set by name what differs from these. */
struct Limits {
    ULONG Devices;           /* that it serves at a time; each interface counts */
    ULONG Endpoints = 1;     /* of a device, without the default endpoint */
    ULONG Transfers = 1;     /* of a device */
    ULONG TransferSize = 64; /* bytes in the buffer of a transfer; at least one packet */
    bool Control = false;    /* whether the driver calls ControlIn and ControlOut */
    ULONG Timers = 0;        /* of a device */
};

/* The numbers of the USB specification. */
enum class EndpointAddress : UCHAR { /* with the direction in bit 7 */
    Default = 0,
    None = 0xFF, /* of a transfer that has not run; no endpoint has it */
};
enum class InterfaceNumber : UCHAR {};
enum class AlternateSetting : UCHAR {};
enum class Interval : UCHAR {};       /* in the unit of the device's speed */
enum class DeviceRelease : USHORT {}; /* in binary-coded decimal */
enum class ClassCode : UCHAR {
    Audio = 1,
    Communications = 2,
    Hid = 3,
    MassStorage = 8,
    CommunicationsData = 10,
    Vendor = 255,
};
enum class SubclassCode : UCHAR {};
enum class ProtocolCode : UCHAR { Keyboard = 1, Mouse = 2 }; /* of ClassCode::Hid */
enum class VendorId : USHORT {};
enum class ProductId : USHORT {};
enum class RequestCode : UCHAR {
    ClearFeature = 1,
    SetFeature = 3,
    GetDescriptor = 6,
    SetInterface = 11,
};
enum class TransferType : ULONG {
    Control = 0,     /* Open refuses it; the default endpoint is not opened */
    Isochronous = 1, /* Open refuses it: it needs other transfers */
    Bulk = USB_ENDPOINT_TRANSFER_TYPE_BULK,
    Interrupt = USB_ENDPOINT_TRANSFER_TYPE_INTERRUPT,
};

/* What became of a transfer that was to start. Unless it is Started, the caller keeps it. */
enum class Outcome : UCHAR {
    Started,
    Empty,   /* the handle has no transfer */
    NoData,  /* there is nothing to send */
    TooLong, /* for the transfer, or for a request */
    Removed, /* the endpoint is not open, as after a removal */
};

/* The directions of an endpoint, as the console sees them. */
struct In {
    static constexpr ULONG kDirection = USB_ENDPOINT_DIRECTION_IN;
};
struct Out {
    static constexpr ULONG kDirection = USB_ENDPOINT_DIRECTION_OUT;
};

/*
 * The descriptors. Each points to memory of the kernel or to bytes that the
 * driver has read, or is empty; test that before the use. One of an offer is
 * valid until Add returns, so it cannot be copied into a Device. Keep the
 * numbers that you need, or a copy of what operator* gives.
 */
class DeviceDescriptor : Pinned {
public:
    explicit DeviceDescriptor(const USB_DEVICE_DESCRIPTOR &Descriptor) : Raw(&Descriptor) {}

    VendorId Vendor() const { return VendorId{USB_FIELD16(Raw->idVendor)}; }
    ProductId Product() const { return ProductId{USB_FIELD16(Raw->idProduct)}; }
    DeviceRelease Release() const { return DeviceRelease{USB_FIELD16(Raw->bcdDevice)}; }

private:
    const USB_DEVICE_DESCRIPTOR *Raw;
};

class InterfaceDescriptor : Pinned {
public:
    explicit InterfaceDescriptor(const USB_INTERFACE_DESCRIPTOR *Descriptor) : Raw(Descriptor) {}

    explicit operator bool() const { return Raw != nullptr; }
    InterfaceNumber Number() const { return InterfaceNumber{Raw->bInterfaceNumber}; }
    AlternateSetting Setting() const { return AlternateSetting{Raw->bAlternateSetting}; }
    ClassCode Class() const { return ClassCode{Raw->bInterfaceClass}; }
    SubclassCode Subclass() const { return SubclassCode{Raw->bInterfaceSubClass}; }
    ProtocolCode Protocol() const { return ProtocolCode{Raw->bInterfaceProtocol}; }

private:
    const USB_INTERFACE_DESCRIPTOR *Raw;
};

template <typename Direction> class EndpointDescriptor : Pinned {
public:
    /* Empty if `Descriptor` is NULL or has the other direction. */
    explicit EndpointDescriptor(const USB_ENDPOINT_DESCRIPTOR *Descriptor)
        : Raw(Descriptor != nullptr && Descriptor->bEndpointAddress >> 7 == Direction::kDirection
                  ? Descriptor
                  : nullptr) {}

    explicit operator bool() const { return Raw != nullptr; }
    EndpointAddress Address() const { return EndpointAddress{Raw->bEndpointAddress}; }
    TransferType Type() const { return TransferType{Raw->bmAttributes & 3UL}; }
    usb::Interval Interval() const { return usb::Interval{Raw->bInterval}; }
    /* In bytes, as the device says; Open refuses 0. */
    ULONG PacketSize() const { return USB_FIELD16(Raw->wMaxPacketSize) & 0x7FF; }
    const USB_ENDPOINT_DESCRIPTOR &operator*() const { return *Raw; }

private:
    const USB_ENDPOINT_DESCRIPTOR *Raw;
};

/* A request to the default endpoint, without its direction and length. */
struct Request {
    enum class Type : UCHAR { Standard = 0x00, Class = 0x20, Vendor = 0x40 };
    enum class Recipient : UCHAR { Device = 0, Interface = 1, Endpoint = 2, Other = 3 };

    Type Kind;
    Recipient Target;
    RequestCode Code;
    USHORT Value;
    USHORT Index; /* the interface or the endpoint, if the request is for one */
};

struct Milliseconds {
    ULONG Count;
};

/* Which Timer of a device has expired. */
enum class TimerId : ULONG {
    None = 0xFFFFFFFF, /* of an empty handle */
};

namespace detail {

/* The state of an endpoint block, 0 when it is free. */
constexpr UCHAR kHeld = 1; /* a handle has it */
constexpr UCHAR kOpen = 2;
constexpr UCHAR kClosing = 4; /* the kernel has it until EndpointClosed */

struct EndpointBlock : Pinned {
    USBD_ASYNC_REQUEST Close; /* its context is the ConnectionBase */
    USHORT PacketSize;
    EndpointAddress Address;
    UCHAR State;
};

struct TransferBlock : Pinned {
    USBD_CONTROL_TRANSFER Request; /* first: completion routines get its address */
    PUCHAR Buffer;
    ULONG Capacity;
    EndpointAddress Endpoint; /* of the last run since the block was free */
    bool Held;                /* by a handle or by the kernel */
};

/* An endpoint that is Open has a connection with a node. */
struct ConnectionBase : Pinned {
    PUSBD_DEVICE_NODE Node;
    /*
     * How many mailboxes the device has open. What comes through one is for this device, so the
     * next one gets another place until they are closed.
     */
    ULONG Mailboxes;
};

/* Prepares a call that the kernel makes in the order of the routines of USB drivers. */
XBOX360_DRIVER_CODE inline void PrepareCall(PKDPC Call, PKDEFERRED_ROUTINE Routine,
                                            PVOID Context) {
    KeInitializeDpc(Call, Routine, Context);
    Call->TargetNumber = 3; /* hardware thread 2, on which the kernel runs all of them */
}

/*
 * The kernel can call the routine of a timer that was stopped: it takes all timers that are due off
 * its list, and then calls their routines one after the other. The first can stop the second, or
 * close its device. So a timer lies in the module, where nothing frees it, and remembers from when
 * on it was meant to expire.
 */
struct TimerBlock : Pinned {
    KDPC Call; /* its context is the ConnectionBase; first: the routine gets its address */
    KTIMER Timer;
    ULONGLONG Due; /* 0 while it is stopped */
    TimerId Id;
    bool Held;
};

template <ULONG kCount> struct TimerBlocks {
    TimerBlock Blocks[kCount];
};
template <> struct TimerBlocks<0> {};

XBOX360_DRIVER_CODE inline void StartTimer(TimerBlock *Block, ULONG Milliseconds) {
    /* In units of 100 ns. The kernel takes a negative time as one from now on, and 0 as passed. */
    LONGLONG After = Milliseconds != 0 ? Milliseconds * 10000LL : 1;

    /* Read first, so the kernel's time is not before this one. */
    Block->Due = KeQueryInterruptTime() + After;
    KeSetTimerEx(&Block->Timer, -After, 0, &Block->Call);
}

XBOX360_DRIVER_CODE inline void StopTimer(TimerBlock *Block) {
    if (Block->Due != 0) {
        Block->Due = 0;
        KeCancelTimer(&Block->Timer);
    }
}

inline ConnectionBase *ConnectionOf(EndpointBlock *Endpoint) {
    return static_cast<ConnectionBase *>(Endpoint->Close.CompletionContext);
}

/* Starts the close of an open endpoint; `State` is what else is true of the block. */
XBOX360_DRIVER_CODE inline void BeginClose(EndpointBlock *Endpoint, UCHAR State) {
    Endpoint->State = State | kClosing;
    UsbdQueueCloseEndpoint(ConnectionOf(Endpoint)->Node, &Endpoint->Close);
}

/* Gives the block and its buffer to the kernel, and the routine of the block the context. */
__attribute__((always_inline)) inline void StartFor(PVOID Context, EndpointBlock *Endpoint,
                                                    TransferBlock *Block, ULONG Length,
                                                    bool Input) {
    PUSBD_ASYNC_TRANSFER Transfer = &Block->Request.Transfer;

    Block->Endpoint = Endpoint->Address;
    Transfer->CompletionContext = Context;
    Transfer->EndpointHandle = Endpoint->Close.EndpointHandle;
    Transfer->AllowShortTransfer = Input;
    /* Without data only a control transfer is allowed, and only with no buffer. */
    Transfer->TransferBuffer = Length != 0 ? Block->Buffer : nullptr;
    Transfer->TransferLength = Length;
    /* The driver of a high-speed controller cancels without a count, and the last one would stay. */
    Transfer->TransferLengthCompleted = 0;
    UsbdQueueAsyncTransfer(ConnectionOf(Endpoint)->Node, Transfer);
}

XBOX360_DRIVER_CODE inline void Start(EndpointBlock *Endpoint, TransferBlock *Block, ULONG Length,
                                      bool Input) {
    StartFor(ConnectionOf(Endpoint), Endpoint, Block, Length, Input);
}

/*
 * The most bytes of a request. The kernel's driver of high-speed controllers takes the data of
 * one in a single descriptor for five pages of 4 KiB, and a buffer may start at any byte of the
 * first.
 */
constexpr ULONG kRequestLimit = 0x4000;

/* What <xbox360/driver/usb_threads.hpp> does with the handles. */
template <typename Driver> struct Access;

} // namespace detail

template <typename Driver, typename Direction> class Endpoint;
template <typename Driver> class Connection;
template <typename Driver> class Host;
template <typename Driver> class Offer;

/* A transfer of a driver that does not run, with its buffer. */
template <typename Driver> class Transfer {
public:
    Transfer() = default;
    Transfer(Transfer &&Other) noexcept : Block(Other.Release()) {}
    Transfer &operator=(Transfer &&Other) noexcept {
        detail::TransferBlock *Owned = Other.Release();

        Free();
        Block = Owned;
        return *this;
    }
    ~Transfer() { Free(); }

    explicit operator bool() const { return Block != nullptr; }

    /*
     * The buffer, and how many bytes at its start are data: those that the last
     * run moved, or what SetLength says since. Capacity() bytes fit.
     */
    PUCHAR Data() const { return Block != nullptr ? Block->Buffer : nullptr; }
    ULONG Length() const {
        return Block != nullptr ? Block->Request.Transfer.TransferLengthCompleted : 0;
    }
    ULONG Capacity() const { return Block != nullptr ? Block->Capacity : 0; }

    /*
     * After the driver has written `Length` bytes to the buffer. False if they do not fit, or if
     * there is no transfer.
     */
    [[nodiscard]] bool SetLength(ULONG Length) const {
        if (Block == nullptr || Length > Block->Capacity) {
            return false;
        }
        Block->Request.Transfer.TransferLengthCompleted = Length;
        return true;
    }

    /* The endpoint of the last run, and None if the transfer has not run since TakeTransfer. */
    EndpointAddress Address() const {
        return Block != nullptr ? Block->Endpoint : EndpointAddress::None;
    }

    /* Whether the last run was a request with this code. */
    bool WasRequest(RequestCode Code) const {
        return Address() == EndpointAddress::Default &&
               RequestCode{Block->Request.SetupPacket.Request} == Code;
    }

private:
    template <typename, typename> friend class Endpoint;
    friend Connection<Driver>;
    friend Host<Driver>;
    friend detail::Access<Driver>;

    explicit Transfer(detail::TransferBlock *Owned) : Block(Owned) {}

    detail::TransferBlock *Release() {
        detail::TransferBlock *Owned = Block;

        Block = nullptr;
        return Owned;
    }

    void Free() {
        if (Block != nullptr) {
            Block->Held = false;
        }
    }

    detail::TransferBlock *Block = nullptr;
};

/* An open endpoint of a driver. */
template <typename Driver, typename Direction> class Endpoint {
public:
    Endpoint() = default;
    Endpoint(Endpoint &&Other) noexcept : Block(Other.Release()) {}
    Endpoint &operator=(Endpoint &&Other) noexcept {
        detail::EndpointBlock *Owned = Other.Release();

        Drop();
        Block = Owned;
        return *this;
    }
    ~Endpoint() { Drop(); }

    explicit operator bool() const { return Block != nullptr; }
    EndpointAddress Address() const {
        return Block != nullptr ? Block->Address : EndpointAddress::None;
    }

    /*
     * Reads one packet. Use it for reports and other data that comes in single
     * packets. When the device was removed, this and Read only free the
     * transfer.
     */
    void ReadPacket(Transfer<Driver> Free) const {
        if (Free && IsOpen()) {
            /* It fits: Open compared the size with the limit of the driver. */
            Start(Free, Block->PacketSize);
        }
    }

    /* Reads until the buffer is full or a packet comes that is not. */
    void Read(Transfer<Driver> Free) const {
        if (Free && IsOpen()) {
            Start(Free, Free.Capacity());
        }
    }

    /* Sends the data of the transfer. */
    [[nodiscard]] Outcome Write(Transfer<Driver> &&Filled) const {
        static_assert(Direction::kDirection == Out::kDirection, "this endpoint only reads");
        ULONG Length = Filled.Length();

        if (!Filled) {
            return Outcome::Empty;
        }
        if (Length == 0) {
            return Outcome::NoData;
        }
        if (!IsOpen()) {
            return Outcome::Removed;
        }
        detail::Start(Block, Filled.Release(), Length, false);
        return Outcome::Started;
    }

    /*
     * Lets transfers run again after one failed. The device has to forget the
     * error too: send it RequestCode::ClearFeature with the value 0 and the
     * address of the endpoint as the index.
     */
    void Reset() const {
        if (IsOpen()) {
            UsbdResetEndpoint(detail::ConnectionOf(Block)->Node, Block->Close.EndpointHandle);
        }
    }

private:
    friend Connection<Driver>;
    friend detail::Access<Driver>;

    explicit Endpoint(detail::EndpointBlock *Owned) : Block(Owned) {}

    bool IsOpen() const { return Block != nullptr && (Block->State & detail::kOpen) != 0; }

    void Start(Transfer<Driver> &Free, ULONG Length) const {
        static_assert(Direction::kDirection == In::kDirection, "this endpoint only writes");

        detail::Start(Block, Free.Release(), Length, true);
    }

    detail::EndpointBlock *Release() {
        detail::EndpointBlock *Owned = Block;

        Block = nullptr;
        return Owned;
    }

    void Drop() {
        if (IsOpen()) {
            detail::BeginClose(Block, 0);
        } else if (Block != nullptr) {
            Block->State &= ~detail::kHeld;
        }
    }

    detail::EndpointBlock *Block = nullptr;
};

/* The endpoints of a driver, by their direction. */
template <typename Driver> using Input = Endpoint<Driver, In>;
template <typename Driver> using Output = Endpoint<Driver, Out>;

/*
 * A timer of a device. It expires once for each start, with a call of Expired. One that is to
 * repeat is started again there. The destructor stops it. After that, and after the removal of the
 * device, no call comes.
 */
template <typename Driver> class Timer {
public:
    Timer() = default;
    Timer(Timer &&Other) noexcept : Block(Other.Release()) {}
    Timer &operator=(Timer &&Other) noexcept {
        detail::TimerBlock *Owned = Other.Release();

        Free();
        Block = Owned;
        return *this;
    }
    ~Timer() { Free(); }

    explicit operator bool() const { return Block != nullptr; }

    /*
     * Lets the timer expire once, after this time or up to some milliseconds later. If it runs
     * already, only the new time counts.
     */
    void Start(Milliseconds After) const {
        if (Block != nullptr) {
            detail::StartTimer(Block, After.Count);
        }
    }
    void Stop() const {
        if (Block != nullptr) {
            detail::StopTimer(Block);
        }
    }

    /* Whether Expired will still be called. */
    bool IsRunning() const { return Block != nullptr && Block->Due != 0; }

    /* Tells the timers of a device apart. */
    TimerId Id() const { return Block != nullptr ? Block->Id : TimerId::None; }

private:
    friend Connection<Driver>;

    explicit Timer(detail::TimerBlock *Owned) : Block(Owned) {}

    detail::TimerBlock *Release() {
        detail::TimerBlock *Owned = Block;

        Block = nullptr;
        return Owned;
    }

    void Free() {
        if (Block != nullptr) {
            detail::StopTimer(Block);
            Block->Held = false;
        }
    }

    detail::TimerBlock *Block = nullptr;
};

/* A device that the driver serves. `Connection->Member` is a member of its Device object. */
template <typename Driver> class Connection : private detail::ConnectionBase {
public:
    typename Driver::Device &operator*() { return Object.Get(); }
    typename Driver::Device *operator->() { return &Object.Get(); }

    /* A transfer of the device that is free, or an empty handle. */
    Transfer<Driver> TakeTransfer() {
        for (detail::TransferBlock &Block : Transfers) {
            if (!Block.Held) {
                Block.Held = true;
                Block.Endpoint = EndpointAddress::None;
                Block.Request.Transfer.TransferLengthCompleted = 0;
                return Transfer<Driver>(&Block);
            }
        }
        return Transfer<Driver>();
    }

    /* A timer of the device that is free, or an empty handle. */
    Timer<Driver> TakeTimer() {
        static_assert(Driver::kLimits.Timers != 0, "set Timers in kLimits");
        for (detail::TimerBlock &Block : Timers.Blocks) {
            if (!Block.Held) {
                Block.Held = true;
                return Timer<Driver>(&Block);
            }
        }
        return Timer<Driver>();
    }

    /*
     * An empty handle, and the reason in Status, if it fails. The endpoint is a
     * bulk or an interrupt one, and a packet of it must fit in a transfer. In
     * Completed it opens endpoints of an alternate setting, whose descriptors the
     * driver has read from the device.
     */
    template <typename Direction>
    [[nodiscard]] Endpoint<Driver, Direction> Open(const EndpointDescriptor<Direction> &Descriptor,
                                                   NTSTATUS &Status) {
        if (!Descriptor) {
            Status = STATUS_INVALID_PARAMETER;
            return Endpoint<Driver, Direction>();
        }
        return Endpoint<Driver, Direction>(OpenBlock(*Descriptor, Status));
    }

    /*
     * Send a request to the default endpoint: one that asks for Length bytes, and
     * one with the data of the transfer, if it has any. At most 16 KiB.
     */
    [[nodiscard]] Outcome ControlIn(Transfer<Driver> &&Free, const Request &Setup, USHORT Length) {
        return Control(Free, Setup, Length, true);
    }
    [[nodiscard]] Outcome ControlOut(Transfer<Driver> &&Filled, const Request &Setup) {
        return Control(Filled, Setup, Filled.Length(), false);
    }

private:
    friend Host<Driver>;
    friend Offer<Driver>;
    friend detail::Access<Driver>;

    static constexpr ULONG kBlocks = Driver::kLimits.Endpoints + Driver::kLimits.Control;

    XBOX360_DRIVER_CODE detail::EndpointBlock *OpenBlock(const USB_ENDPOINT_DESCRIPTOR &Descriptor,
                                                         NTSTATUS &Status) {
        ULONG PacketSize = USB_FIELD16(Descriptor.wMaxPacketSize) & 0x7FF;
        ULONG Type = Descriptor.bmAttributes & 3;

        /*
         * The kernel would not return from a transfer to an endpoint with packets of 0 bytes, and
         * would take a transfer for something else on a control or an isochronous endpoint.
         */
        if (PacketSize - 1 >= Driver::kLimits.TransferSize ||
            Type < static_cast<ULONG>(TransferType::Bulk)) {
            Status = STATUS_INVALID_PARAMETER;
            return nullptr;
        }
        Status = STATUS_INSUFFICIENT_RESOURCES;
        for (ULONG Index = 0; Index < Driver::kLimits.Endpoints; Index++) {
            detail::EndpointBlock *Block = &Endpoints[Index];

            if (Block->State != 0) {
                continue;
            }
            Status = UsbdOpenEndpoint(Node, Type, Descriptor.bEndpointAddress, PacketSize,
                                      Descriptor.bInterval, &Block->Close.EndpointHandle);
            if (!NT_SUCCESS(Status)) {
                return nullptr;
            }
            Block->PacketSize = PacketSize;
            Block->Address = EndpointAddress{Descriptor.bEndpointAddress};
            Block->State = detail::kOpen | detail::kHeld;
            return Block;
        }
        return nullptr;
    }

    Outcome Control(Transfer<Driver> &Moved, const Request &Setup, ULONG Length, bool Input) {
        static_assert(Driver::kLimits.Control, "set Control in kLimits");
        detail::EndpointBlock &Default = Endpoints[Driver::kLimits.Endpoints];

        if (!Moved) {
            return Outcome::Empty;
        }
        if (Length > Moved.Capacity() || Length > detail::kRequestLimit) {
            return Outcome::TooLong;
        }
        if ((Default.State & detail::kOpen) == 0) {
            return Outcome::Removed;
        }
        detail::TransferBlock *Block = Moved.Release();

        Block->Request.SetupPacket = {
            static_cast<UCHAR>((Input ? 0x80 : 0) | static_cast<UCHAR>(Setup.Kind) |
                               static_cast<UCHAR>(Setup.Target)),
            static_cast<UCHAR>(Setup.Code),
            USB_FIELD16(Setup.Value),
            USB_FIELD16(Setup.Index),
            USB_FIELD16(static_cast<USHORT>(Length)),
        };
        detail::Start(&Default, Block, Length, Input);
        return Outcome::Started;
    }

    /* The device is served: accepted and not removed. */
    bool IsServed() const { return !Object.IsEmpty() && !Removing; }

    /* Whether no endpoint is in one of the states `State`. */
    bool IsNone(UCHAR State) const {
        for (const detail::EndpointBlock &Block : Endpoints) {
            if ((Block.State & State) != 0) {
                return false;
            }
        }
        return true;
    }

    /*
     * Nothing of an earlier device is left, also no handle that the driver kept. An endpoint
     * that is open or closing has a node.
     */
    bool IsFree() const {
        if (Node != nullptr || Mailboxes != 0 || !IsNone(detail::kHeld)) {
            return false;
        }
        for (const detail::TransferBlock &Block : Transfers) {
            if (Block.Held) {
                return false;
            }
        }
        if constexpr (Driver::kLimits.Timers != 0) {
            for (const detail::TimerBlock &Block : Timers.Blocks) {
                if (Block.Held) {
                    return false;
                }
            }
        }
        return true;
    }

    void OpenDefault() {
        if constexpr (Driver::kLimits.Control) {
            detail::EndpointBlock &Default = Endpoints[Driver::kLimits.Endpoints];

            if (NT_SUCCESS(UsbdOpenDefaultEndpoint(Node, &Default.Close.EndpointHandle))) {
                Default.State = detail::kOpen;
            }
        }
    }

    XBOX360_DRIVER_CODE void CloseAll() {
        for (ULONG Index = 0; Index < Driver::kLimits.Endpoints; Index++) {
            detail::EndpointBlock *Block = &Endpoints[Index];

            if ((Block->State & detail::kOpen) != 0) {
                detail::BeginClose(Block, detail::kHeld);
            }
        }
        if constexpr (Driver::kLimits.Control) {
            detail::EndpointBlock &Default = Endpoints[Driver::kLimits.Endpoints];

            if ((Default.State & detail::kOpen) != 0) {
                Default.State = detail::kClosing;
                UsbdQueueCloseDefaultEndpoint(Node, &Default.Close);
            }
        }
    }

    /* The last step of a removal, once the kernel has closed all endpoints. */
    XBOX360_DRIVER_CODE __attribute__((noinline)) void FinishRemoval() {
        if (!Removing || !IsNone(detail::kOpen | detail::kClosing)) {
            return;
        }
        /* There is none for a device that the driver refused. */
        if (!Object.IsEmpty()) {
            Object.Destroy();
        }
        Removing = false;
        PUSBD_DEVICE_NODE Removed = Node;

        Node = nullptr;
        UsbdRemoveDeviceComplete(Removed);
    }

    bool Removing;
    Place<typename Driver::Device> Object;
    detail::EndpointBlock Endpoints[kBlocks];
    detail::TransferBlock Transfers[Driver::kLimits.Transfers];
    [[no_unique_address]] detail::TimerBlocks<Driver::kLimits.Timers> Timers;
};

/*
 * A device that Supports has claimed. The kernel gets the answer when Add
 * returns: the driver serves the device if Add called Accept, else it does not,
 * and what it opened is closed.
 *
 * The kernel may free a refused device at once, which nothing may use then. So
 * a device for which an endpoint was opened stays with the driver until it is
 * unplugged, without function. It takes one of Limits::Devices. No other driver
 * misses it: the kernel asks none after Supports said yes.
 *
 * A driver cannot answer later. While an offer is open, the kernel sets up no
 * other device of the controller, and a kernel for development stops 15 seconds
 * after the start of the controllers. If the device is unplugged before a late
 * answer, the kernel removes its other interfaces twice. So a device that must
 * be asked something first is accepted, and stays without function if the reply
 * does not suit.
 */
template <typename Driver> class Offer : Pinned {
public:
    DeviceDescriptor Descriptor() const {
        return DeviceDescriptor(*UsbdGetDeviceDescriptor(Offered.Node));
    }

    /* Endpoint `Index`, from 0, of those of the interface that have this type and direction. */
    template <typename Direction>
    EndpointDescriptor<Direction> FindEndpoint(TransferType Type, ULONG Index = 0) const {
        return EndpointDescriptor<Direction>(UsbdGetEndpointDescriptor(
            Offered.Node, Index, static_cast<ULONG>(Type), Direction::kDirection));
    }

    /* As those of Connection. */
    Transfer<Driver> TakeTransfer() { return Offered.TakeTransfer(); }
    Timer<Driver> TakeTimer() { return Offered.TakeTimer(); }

    template <typename Direction>
    [[nodiscard]] Endpoint<Driver, Direction> Open(const EndpointDescriptor<Direction> &Descriptor,
                                                   NTSTATUS &Status) {
        return Offered.Open(Descriptor, Status);
    }

    /* Serves the device, with a Device object of these members. A second call changes nothing. */
    template <typename... Arguments> Connection<Driver> &Accept(Arguments &&...Members) {
        if (Offered.Object.IsEmpty()) {
            Offered.Object.Create(static_cast<Arguments &&>(Members)...);
            Offered.OpenDefault();
        }
        return Offered;
    }

private:
    friend Host<Driver>;
    friend detail::Access<Driver>;

    explicit Offer(Connection<Driver> &Free) : Offered(Free) {}

    Connection<Driver> &Offered;
};

/* The driver as the kernel sees it. XBOX360_USB_DRIVER uses it. */
template <typename Driver> class Host {
    static constexpr Limits kLimits = Driver::kLimits;

    static_assert(kLimits.Devices != 0, "set Devices in kLimits");
    static_assert(kLimits.Transfers != 0 && kLimits.TransferSize != 0);
    static_assert(kLimits.Endpoints != 0 || kLimits.Control);
    static_assert(1ULL * kLimits.Devices * kLimits.Transfers <= 0x7FFFFFFF / kLimits.TransferSize,
                  "the buffers of the driver do not fit in memory");

public:
    XBOX360_DRIVER_CODE static bool Prepare(HANDLE Module, PUSBD_DRIVER_SUPPORTS_DEVICE Supports,
                                            PUSBD_DRIVER_ADD_DEVICE Add,
                                            PUSBD_DRIVER_REMOVE_DEVICE Remove,
                                            PUSBD_ASYNC_TRANSFER_COMPLETION Completed,
                                            PUSBD_CLOSE_ENDPOINT_COMPLETION Closed) {
        PUCHAR Buffer = static_cast<PUCHAR>(MmAllocatePhysicalMemory(
            MM_SYSTEM_REGION, kLimits.Devices * kLimits.Transfers * kLimits.TransferSize,
            PAGE_READWRITE));

        if (Buffer == nullptr) {
            return false;
        }
        Buffers = Buffer;
        for (Connection<Driver> &Device : Devices) {
            for (detail::EndpointBlock &Block : Device.Endpoints) {
                Block.Close.CompletionContext = static_cast<detail::ConnectionBase *>(&Device);
                Block.Close.CompletionRoutine = Closed;
            }
            for (detail::TransferBlock &Block : Device.Transfers) {
                Block.Request.Transfer.CompletionRoutine = Completed;
                Block.Buffer = Buffer;
                Block.Capacity = kLimits.TransferSize;
                Buffer += kLimits.TransferSize;
            }
        }
        Object.SupportsDevice = Supports;
        Object.AddDevice = Add;
        Object.RemoveDevice = Remove;
        Instance.Create();
        if (!NT_SUCCESS(Instance.Get().Load(Module))) {
            Discard();
            return false;
        }
        return true;
    }

    /* Before the registration. A driver without timers does not refer to the routine. */
    static void PrepareTimers([[maybe_unused]] PKDEFERRED_ROUTINE Expired) {
        if constexpr (kLimits.Timers != 0) {
            for (Connection<Driver> &Device : Devices) {
                ULONG Index = 0;

                for (detail::TimerBlock &Block : Device.Timers.Blocks) {
                    detail::PrepareCall(&Block.Call, Expired,
                                        static_cast<detail::ConnectionBase *>(&Device));
                    KeInitializeTimerEx(&Block.Timer, NotificationTimer, PROCESS_TYPE_SYSTEM);
                    Block.Id = TimerId{Index++};
                }
            }
        }
    }

    static void Discard() {
        Instance.Destroy();
        MmFreePhysicalMemory(MM_SYSTEM_REGION, Buffers);
    }

    static void Register() { UsbdRegisterDriverObject(&Object); }

    XBOX360_DRIVER_CODE static LOGICAL SupportsDevice(PUSB_INTERFACE_DESCRIPTOR Interface,
                                                      PUSB_DEVICE_DESCRIPTOR Descriptor,
                                                      PUSBD_DRIVER_OBJECT) {
        return FindFree() != nullptr && Instance.Get().Supports(DeviceDescriptor(*Descriptor),
                                                                InterfaceDescriptor(Interface));
    }

    XBOX360_DRIVER_CODE static VOID AddDevice(PUSBD_DEVICE_NODE Node) {
        Connection<Driver> *Free = FindFree();
        NTSTATUS Status = STATUS_UNSUCCESSFUL;

        if (Free != nullptr) {
            Offer<Driver> Offered(*Free);

            Node->DeviceExtension = Free;
            Free->Node = Node;
            Instance.Get().Add(Offered);
            if (!Free->IsServed()) {
                Free->CloseAll();
            }
            /*
             * The kernel may free a refused node at once. So one that a close still needs is
             * accepted, and served by nobody.
             */
            if (Free->IsServed() || !Free->IsNone(detail::kOpen | detail::kClosing)) {
                Status = STATUS_SUCCESS;
            } else {
                Free->Node = nullptr;
            }
        }
        UsbdAddDeviceComplete(Node, Status);
    }

    XBOX360_DRIVER_CODE static VOID RemoveDevice(PUSBD_DEVICE_NODE Node) {
        Connection<Driver> *Device = static_cast<Connection<Driver> *>(Node->DeviceExtension);

        Device->Removing = true;
        Device->CloseAll();
        Device->FinishRemoval();
    }

    XBOX360_DRIVER_CODE static VOID TransferCompleted(PUSBD_ASYNC_TRANSFER Raw, NTSTATUS Status) {
        Connection<Driver> *Device = ConnectionOf(Raw->CompletionContext);
        Transfer<Driver> Ended(reinterpret_cast<detail::TransferBlock *>(Raw));

        /* Bytes after those that were asked for are not data, whatever the count says. */
        if (Raw->TransferLengthCompleted > Raw->TransferLength) {
            Raw->TransferLengthCompleted = Raw->TransferLength;
        }
        if (Device->IsServed()) {
            Instance.Get().Completed(*Device, Move(Ended), Status);
        }
    }

    XBOX360_DRIVER_CODE static VOID EndpointClosed(PUSBD_ASYNC_REQUEST Raw, NTSTATUS) {
        reinterpret_cast<detail::EndpointBlock *>(Raw)->State &= detail::kHeld;
        ConnectionOf(Raw->CompletionContext)->FinishRemoval();
    }

    XBOX360_DRIVER_CODE static VOID TimerExpired(PKDPC Call, PVOID Context, PVOID, PVOID) {
        if constexpr (kLimits.Timers != 0) {
            detail::TimerBlock *Block = reinterpret_cast<detail::TimerBlock *>(Call);
            Connection<Driver> *Device = ConnectionOf(Context);

            /* Else it was stopped, or started anew, after the kernel had decided to call. */
            if (Block->Due != 0 && Block->Due <= KeQueryInterruptTime()) {
                Block->Due = 0;
                if (Device->IsServed()) {
                    Instance.Get().Expired(*Device, Block->Id);
                }
            }
        }
    }

    /* Calls the function with the driver and the device. False if the device was removed. */
    template <typename Function> static bool Serve(Connection<Driver> &Device, Function Call) {
        if (!Device.IsServed()) {
            return false;
        }
        Call(Instance.Get(), Device);
        return true;
    }

private:
    static Connection<Driver> *ConnectionOf(PVOID Context) {
        return static_cast<Connection<Driver> *>(static_cast<detail::ConnectionBase *>(Context));
    }

    XBOX360_DRIVER_CODE __attribute__((noinline)) static Connection<Driver> *FindFree() {
        for (Connection<Driver> &Device : Devices) {
            if (Device.IsFree()) {
                return &Device;
            }
        }
        return nullptr;
    }

    /* Never destroyed: the kernel keeps a registered driver. */
    static inline USBD_DRIVER_OBJECT Object;
    static inline Place<Driver> Instance;
    static inline Connection<Driver> Devices[kLimits.Devices];
    static inline PUCHAR Buffers;
};

} // namespace xbox360::usb

/* The entries of the driver for the kernel. `Driver` is the plain name of the class. */
#define XBOX360_USB_DRIVER(Driver)                                                                 \
    XBOX360_CALLBACK_AS(::xbox360::usb::Host<Driver>::SupportsDevice, Driver##_supports);          \
    XBOX360_CALLBACK_AS(::xbox360::usb::Host<Driver>::AddDevice, Driver##_add);                    \
    XBOX360_CALLBACK_AS(::xbox360::usb::Host<Driver>::RemoveDevice, Driver##_remove);              \
    XBOX360_CALLBACK_AS(::xbox360::usb::Host<Driver>::TransferCompleted, Driver##_completed);      \
    XBOX360_CALLBACK_AS(::xbox360::usb::Host<Driver>::EndpointClosed, Driver##_closed);            \
    XBOX360_CALLBACK_AS(::xbox360::usb::Host<Driver>::TimerExpired, Driver##_expired);             \
    template <> struct xbox360::Registration<Driver> : ::xbox360::usb::Host<Driver> {              \
        static bool Prepare(HANDLE Module) {                                                       \
            using Host = ::xbox360::usb::Host<Driver>;                                             \
                                                                                                   \
            Host::PrepareTimers(XBOX360_CALLBACK_AS_OF(Host::TimerExpired, Driver##_expired));     \
            return Host::Prepare(Module,                                                           \
                                 XBOX360_CALLBACK_AS_OF(Host::SupportsDevice, Driver##_supports),  \
                                 XBOX360_CALLBACK_AS_OF(Host::AddDevice, Driver##_add),            \
                                 XBOX360_CALLBACK_AS_OF(Host::RemoveDevice, Driver##_remove),      \
                                 XBOX360_CALLBACK_AS_OF(Host::TransferCompleted,                   \
                                                        Driver##_completed),                       \
                                 XBOX360_CALLBACK_AS_OF(Host::EndpointClosed, Driver##_closed));   \
        }                                                                                          \
    }

#endif
