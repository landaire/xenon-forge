/*
 * What other threads give a device of a USB driver (<xbox360/driver/usb.hpp>).
 *
 * A Mailbox is for messages of some bytes, now and then: each is copied into it
 * and out of it. An Outlet is for data that goes to the device, such as the
 * frames of a network: it is copied once, into the buffer that the controller
 * reads.
 *
 * Both lie in the module for good, and are the address for every thread. A
 * device opens one in Add or Completed and keeps the handle in its Device
 * object. What the threads give is for that device, until the handle is
 * destroyed. The next device begins with an empty one.
 *
 * Post and Send never wait, and can be called on every hardware thread, up to
 * DISPATCH_LEVEL. The driver gets their work in the order of its other
 * routines.
 */

#ifndef XBOX360_DRIVER_USB_THREADS_HPP
#define XBOX360_DRIVER_USB_THREADS_HPP

#include <xbox360/driver/spin_lock.hpp>
#include <xbox360/driver/usb.hpp>

namespace xbox360::usb {

/* What became of a message. Unless it is Accepted, the caller keeps it. */
enum class PostOutcome : UCHAR {
    Accepted, /* it waits for the device; when that is unplugged before, it is dropped */
    Closed,   /* no device has the mailbox open */
    Full,     /* as many messages wait as there is room for */
};

/* What became of data. */
enum class SendOutcome : UCHAR {
    Accepted, /* it waits for the controller; when the device is unplugged before, it is dropped */
    NoData,   /* there is nothing to send */
    TooLong,  /* for a transfer of the driver */
    Closed,   /* no device has the outlet open */
    Full,     /* all transfers of the outlet are filled or run */
};

/* What became of an outlet that was to open. Unless it is Opened, the caller keeps the endpoint. */
enum class OutletOutcome : UCHAR {
    Opened,
    Empty,           /* the handle has no endpoint */
    OtherDevice,     /* the endpoint is one of another device */
    InUse,           /* by another device, or the last transfers of one have not ended */
    NoFreeTransfers, /* the driver holds too many of the device itself */
};

/* A part of the data of a transfer. */
struct Part {
    const void *Data;
    ULONG Length;
};

namespace detail {

using ::xbox360::detail::SpinLocked;

/* The calls that other threads ask for, and the lock for what they share with the driver. */
struct Shared : Pinned {
    constexpr explicit Shared(PKDEFERRED_ROUTINE Run) : Routine(Run) {}

    /* Before the first request, in a routine of the driver. */
    void Prepare(PVOID Context) {
        /* Once: the kernel can still have it from the last device. */
        if (!Prepared) {
            Prepared = true;
            PrepareCall(&Call, Routine, Context);
        }
    }

    /* Asks for one call after this. Nothing changes when one is asked for that has not begun. */
    void Request() { KeInsertQueueDpc(&Call, nullptr, nullptr); }

    PKDEFERRED_ROUTINE Routine;
    KDPC Call = {};
    KSPIN_LOCK Lock = 0;
    bool Prepared = false;
    bool IsOpen = false; /* with the lock */
};

template <typename Driver> struct Access {
    static Connection<Driver> *DeviceOf(Connection<Driver> &Device) { return &Device; }
    static Connection<Driver> *DeviceOf(Offer<Driver> &Offer) { return &Offer.Offered; }

    static ULONG &MailboxesOf(Connection<Driver> &Device) { return Device.Mailboxes; }

    static bool IsOf(const Output<Driver> &Handle, Connection<Driver> &Device) {
        return ConnectionOf(Handle.Block) == static_cast<ConnectionBase *>(&Device);
    }

    static TransferBlock *TakeTransfer(Connection<Driver> &Device) {
        return Device.TakeTransfer().Release();
    }

    static EndpointBlock *BlockOf(const Output<Driver> &Handle) { return Handle.Block; }
};

} // namespace detail

template <typename Driver, typename Message, ULONG kRoom> class Mailbox;
template <typename Driver, ULONG kTransfers> class Outlet;

/*
 * A mailbox that a device has open. The destructor closes it and drops the messages that wait. An
 * empty handle has none.
 */
template <typename Driver, typename Message, ULONG kRoom> class OpenMailbox {
public:
    OpenMailbox() = default;
    OpenMailbox(OpenMailbox &&Other) noexcept : Opened(Other.Release()) {}
    OpenMailbox &operator=(OpenMailbox &&Other) noexcept {
        Mailbox<Driver, Message, kRoom> *Owned = Other.Release();

        Close();
        Opened = Owned;
        return *this;
    }
    ~OpenMailbox() { Close(); }

    explicit operator bool() const { return Opened != nullptr; }

private:
    friend Mailbox<Driver, Message, kRoom>;

    explicit OpenMailbox(Mailbox<Driver, Message, kRoom> *Owned) : Opened(Owned) {}

    Mailbox<Driver, Message, kRoom> *Release() {
        Mailbox<Driver, Message, kRoom> *Owned = Opened;

        Opened = nullptr;
        return Owned;
    }

    void Close() {
        if (Opened != nullptr) {
            Opened->Close();
        }
    }

    Mailbox<Driver, Message, kRoom> *Opened = nullptr;
};

/*
 * Up to kRoom messages that wait for a device. XBOX360_USB_MAILBOX defines one. The driver has a
 * member for each type of message:
 *
 *     void Received(usb::Connection<Class> &, Message);
 *
 * A message is moved while other threads spin, so its move constructor does no more than a copy.
 */
template <typename Driver, typename Message, ULONG kRoom> class Mailbox : Pinned {
    static_assert(kRoom != 0, "a mailbox has room for a message");

public:
    using Handle = OpenMailbox<Driver, Message, kRoom>;

    /* For XBOX360_USB_MAILBOX: `Routine` is the entry of Run. */
    constexpr explicit Mailbox(PKDEFERRED_ROUTINE Routine) : Calls(Routine) {}

    /* Gives the message to the device, for Received. */
    [[nodiscard]] PostOutcome Post(Message &&Posted) {
        detail::SpinLocked Locked(Calls.Lock);

        if (!Calls.IsOpen) {
            return PostOutcome::Closed;
        }
        if (Count == kRoom) {
            return PostOutcome::Full;
        }
        new (Slots[(First + Count) % kRoom].Memory, InPlace{}) Message(Move(Posted));
        Count++;
        /* With the lock, so none comes after the close. */
        Calls.Request();
        return PostOutcome::Accepted;
    }
    [[nodiscard]] PostOutcome Post(const Message &Posted) { return Post(Message(Posted)); }

    /*
     * Opens the mailbox for the device of an offer or a connection. An empty handle when another
     * device has it open.
     */
    template <typename Source> [[nodiscard]] Handle Open(Source &For) {
        if (Device != nullptr) {
            return Handle();
        }
        Device = detail::Access<Driver>::DeviceOf(For);
        detail::Access<Driver>::MailboxesOf(*Device)++;
        Calls.Prepare(this);

        detail::SpinLocked Locked(Calls.Lock);

        Calls.IsOpen = true;
        return Handle(this);
    }

    /* The deferred routine. */
    static VOID Run(PKDPC, PVOID Context, PVOID, PVOID) {
        Mailbox *Box = static_cast<Mailbox *>(Context);

        /*
         * As many can wait now. What comes during these has asked for another call, before which
         * the other drivers have their turn.
         */
        for (ULONG Taken = 0; Taken < kRoom && Box->HasMessage(); Taken++) {
            Message Oldest(Box->TakeMessage());
            bool IsServed =
                Host<Driver>::Serve(*Box->Device, [&](Driver &Object, Connection<Driver> &Served) {
                    Object.Received(Served, Move(Oldest));
                });

            if (!IsServed) {
                /* The device was removed. A driver can have kept the handle. */
                Box->Refuse();
            }
        }
    }

private:
    friend Handle;

    struct Slot {
        alignas(Message) unsigned char Memory[sizeof(Message)];
    };

    bool HasMessage() {
        detail::SpinLocked Locked(Calls.Lock);

        return Count != 0;
    }

    /* Only the routines of the driver take one, so the first is theirs until it does not count. */
    Message TakeMessage() {
        Message *Oldest = __builtin_launder(reinterpret_cast<Message *>(Slots[First].Memory));
        Message Taken(Move(*Oldest));

        Oldest->~Message();

        detail::SpinLocked Locked(Calls.Lock);

        First = (First + 1) % kRoom;
        Count--;
        return Taken;
    }

    /* The threads are told that there is no device. */
    void Refuse() {
        detail::SpinLocked Locked(Calls.Lock);

        Calls.IsOpen = false;
    }

    void Close() {
        detail::Access<Driver>::MailboxesOf(*Device)--;
        Device = nullptr;
        Refuse();
        while (HasMessage()) {
            (void)TakeMessage();
        }
    }

    detail::Shared Calls;
    ULONG First = 0;
    ULONG Count = 0;
    Slot Slots[kRoom] = {};
    /* The device that has it open. Only the routines of the driver use it. */
    Connection<Driver> *Device = nullptr;
};

/*
 * An outlet that a device has open, with the endpoint. The destructor closes both. What waits is
 * dropped, and what runs is cancelled. An empty handle has none.
 */
template <typename Driver, ULONG kTransfers> class OpenOutlet {
public:
    OpenOutlet() = default;
    OpenOutlet(OpenOutlet &&Other) noexcept : Opened(Other.Release()), To(Move(Other.To)) {}
    OpenOutlet &operator=(OpenOutlet &&Other) noexcept {
        Outlet<Driver, kTransfers> *Owned = Other.Release();

        Close();
        Opened = Owned;
        To = Move(Other.To);
        return *this;
    }
    ~OpenOutlet() { Close(); }

    explicit operator bool() const { return Opened != nullptr; }

    /* The endpoint. The driver can send its own transfers on it too. */
    const Output<Driver> &Endpoint() const { return To; }

private:
    friend Outlet<Driver, kTransfers>;

    OpenOutlet(Outlet<Driver, kTransfers> *Owned, Output<Driver> &&Taken)
        : Opened(Owned), To(Move(Taken)) {}

    Outlet<Driver, kTransfers> *Release() {
        Outlet<Driver, kTransfers> *Owned = Opened;

        Opened = nullptr;
        return Owned;
    }

    void Close() {
        if (Opened != nullptr) {
            Opened->Close();
        }
    }

    Outlet<Driver, kTransfers> *Opened = nullptr;
    Output<Driver> To;
};

/*
 * kTransfers transfers of a device that every thread can send, in the order of the calls.
 * XBOX360_USB_OUTLET defines one. The driver has a member for the errors:
 *
 *     void SendFailed(usb::Connection<Class> &, NTSTATUS);
 *
 * After it the endpoint sends no more until its Reset. A transfer that ends well is only free again.
 *
 * The queue consists of the transfers themselves. A sender uses their buffers and what the lock
 * guards. The rest of the blocks belongs to the routines of the driver, as everywhere.
 */
template <typename Driver, ULONG kTransfers> class Outlet : Pinned {
public:
    using Handle = OpenOutlet<Driver, kTransfers>;

    /* For XBOX360_USB_OUTLET: the entries of Run and Completed. */
    constexpr Outlet(PKDEFERRED_ROUTINE Routine, PUSBD_ASYNC_TRANSFER_COMPLETION Ended)
        : Calls(Routine), Completion(Ended) {}

    /*
     * Sends the data as one transfer.
     *
     * The device knows its end by a packet that is not full, and the kernel sends no empty one. So
     * when the length is a multiple of the packet size, add what the protocol allows. For one more
     * byte there is SendShort.
     */
    [[nodiscard]] SendOutcome Send(const void *Data, ULONG Length) {
        Part Whole = {Data, Length};

        return SendParts(&Whole, 1, nullptr);
    }

    /* Sends the parts, one after the other, as one transfer. */
    template <ULONG kParts> [[nodiscard]] SendOutcome Send(const Part (&Parts)[kParts]) {
        return SendParts(Parts, kParts, nullptr);
    }

    /*
     * As Send, with the byte `Pad` behind the data if the last packet would be full. It needs room
     * in the transfer too.
     */
    [[nodiscard]] SendOutcome SendShort(const void *Data, ULONG Length, UCHAR Pad) {
        Part Whole = {Data, Length};

        return SendParts(&Whole, 1, &Pad);
    }
    template <ULONG kParts>
    [[nodiscard]] SendOutcome SendShort(const Part (&Parts)[kParts], UCHAR Pad) {
        return SendParts(Parts, kParts, &Pad);
    }

    /*
     * Opens the outlet for the device of an offer or a connection, with kTransfers of its free
     * transfers. An empty handle if it is not Opened.
     */
    template <typename Source>
    [[nodiscard]] Handle Open(Source &For, Output<Driver> &&To, OutletOutcome &Result) {
        Connection<Driver> *Opening = detail::Access<Driver>::DeviceOf(For);

        Result = Take(*Opening, To);
        if (Result != OutletOutcome::Opened) {
            return Handle();
        }
        Device = Opening;
        Endpoint = detail::Access<Driver>::BlockOf(To);

        Handle Opened(this, Move(To));

        Calls.Prepare(this);

        detail::SpinLocked Locked(Calls.Lock);

        NextFilled = 0;
        NextStarted = 0;
        Calls.IsOpen = true;
        return Opened;
    }

    /* The deferred routine: starts what is filled. */
    XBOX360_DRIVER_CODE static VOID Run(PKDPC, PVOID Context, PVOID, PVOID) {
        Outlet *From = static_cast<Outlet *>(Context);

        for (ULONG Started = 0; Started < kTransfers; Started++) {
            Place *Next;

            {
                detail::SpinLocked Locked(From->Calls.Lock);

                if (From->Waiting == 0) {
                    return;
                }
                Next = &From->Places[From->NextStarted];
                From->NextStarted = (From->NextStarted + 1) % kTransfers;
                From->Waiting--;
            }
            if ((From->Endpoint->State & detail::kOpen) != 0) {
                Next->Running = true;
                detail::StartFor(From, From->Endpoint, Next->Block, Next->Length, false);
            } else {
                /*
                 * The device was removed. The close takes the transfers back, but a driver can have
                 * kept the handle.
                 */
                detail::SpinLocked Locked(From->Calls.Lock);

                From->Calls.IsOpen = false;
            }
        }
    }

    /* The completion routine of the transfers. */
    XBOX360_DRIVER_CODE static VOID Completed(PUSBD_ASYNC_TRANSFER Raw, NTSTATUS Status) {
        Outlet *From = static_cast<Outlet *>(Raw->CompletionContext);
        Place *Ended = From->Places;

        while (Ended->Block != reinterpret_cast<detail::TransferBlock *>(Raw)) {
            Ended++;
        }
        Ended->Running = false;
        if (From->Device == nullptr) {
            From->Release(*Ended);
            return;
        }
        {
            detail::SpinLocked Locked(From->Calls.Lock);

            Ended->Used = false;
        }
        if (!NT_SUCCESS(Status)) {
            Host<Driver>::Serve(*From->Device, [&](Driver &Object, Connection<Driver> &Served) {
                Object.SendFailed(Served, Status);
            });
        }
    }

private:
    friend Handle;

    struct Place {
        detail::TransferBlock *Block;
        ULONG Length;
        bool Used;    /* from the copy until the device has it, with the lock */
        bool Running; /* the kernel has it; only for the routines of the driver */
    };

    /* `Pad` is NULL if the last packet may be full. */
    XBOX360_DRIVER_CODE SendOutcome SendParts(const Part *Parts, ULONG Count, const UCHAR *Pad) {
        ULONG Length = 0;

        for (ULONG Index = 0; Index < Count; Index++) {
            if (Parts[Index].Length > Driver::kLimits.TransferSize - Length) {
                return SendOutcome::TooLong;
            }
            Length += Parts[Index].Length;
        }
        if (Length == 0) {
            return SendOutcome::NoData;
        }

        detail::SpinLocked Locked(Calls.Lock);

        if (!Calls.IsOpen) {
            return SendOutcome::Closed;
        }
        Place &Free = Places[NextFilled];

        if (Free.Used) {
            return SendOutcome::Full;
        }
        /* An open outlet has its endpoint, whose packet size does not change. */
        const bool Pads = Pad != nullptr && Length % Endpoint->PacketSize == 0;

        if (Pads && Length == Driver::kLimits.TransferSize) {
            return SendOutcome::TooLong;
        }
        PUCHAR Buffer = Free.Block->Buffer;

        for (ULONG Index = 0; Index < Count; Index++) {
            if (Parts[Index].Length != 0) {
                __builtin_memcpy(Buffer, Parts[Index].Data, Parts[Index].Length);
                Buffer += Parts[Index].Length;
            }
        }
        if (Pads) {
            *Buffer = *Pad;
            Length++;
        }
        Free.Length = Length;
        Free.Used = true;
        NextFilled = (NextFilled + 1) % kTransfers;
        Waiting++;
        /* With the lock, so none comes after the close. */
        Calls.Request();
        return SendOutcome::Accepted;
    }

    /* Takes the transfers of the device, all or none. */
    XBOX360_DRIVER_CODE OutletOutcome Take(Connection<Driver> &From, const Output<Driver> &To) {
        static_assert(kTransfers != 0 && kTransfers <= Driver::kLimits.Transfers,
                      "an outlet needs as many transfers in the kLimits of the driver");

        if (!To) {
            return OutletOutcome::Empty;
        }
        /* The removal of the other device would close the endpoint. */
        if (!detail::Access<Driver>::IsOf(To, From)) {
            return OutletOutcome::OtherDevice;
        }
        /* Of an outlet that is open, or closed while they ran. */
        for (const Place &Last : Places) {
            if (Last.Block != nullptr) {
                return OutletOutcome::InUse;
            }
        }
        for (Place &Next : Places) {
            Next = {detail::Access<Driver>::TakeTransfer(From), 0, false, false};
            if (Next.Block == nullptr) {
                ReleaseIdle();
                return OutletOutcome::NoFreeTransfers;
            }
            Previous = Next.Block->Request.Transfer.CompletionRoutine;
            Next.Block->Request.Transfer.CompletionRoutine = Completion;
        }
        return OutletOutcome::Opened;
    }

    /* Gives a transfer that does not run back to its device. */
    void Release(Place &Idle) {
        Idle.Block->Request.Transfer.CompletionRoutine = Previous;
        Idle.Block->Held = false;
        Idle.Block = nullptr;
    }

    XBOX360_DRIVER_CODE void ReleaseIdle() {
        for (Place &Idle : Places) {
            if (Idle.Block != nullptr && !Idle.Running) {
                Release(Idle);
            }
        }
    }

    /* The transfers that run come back later, when the endpoint is closed. */
    void Close() {
        Device = nullptr;
        {
            detail::SpinLocked Locked(Calls.Lock);

            Calls.IsOpen = false;
            Waiting = 0;
        }
        ReleaseIdle();
    }

    detail::Shared Calls;
    ULONG NextFilled = 0;  /* the place for the next data; they are used one after the other */
    ULONG NextStarted = 0; /* the first that is filled and not started */
    ULONG Waiting = 0;     /* how many are filled and not started */
    Place Places[kTransfers] = {};

    /*
     * The device that has it open. This and the rest are only for the routines of the driver, but
     * who has the lock of an open outlet can read the packet size of the endpoint.
     */
    Connection<Driver> *Device = nullptr;
    detail::EndpointBlock *Endpoint = nullptr;
    PUSBD_ASYNC_TRANSFER_COMPLETION Completion;
    PUSBD_ASYNC_TRANSFER_COMPLETION Previous = nullptr; /* of transfers that the outlet has not */
};

} // namespace xbox360::usb

/*
 * Defines `Name`, a Mailbox of `Driver` for up to `kRoom` messages of the type `Message`, at file
 * scope. `Name` is a plain name.
 */
#define XBOX360_USB_MAILBOX(Driver, Name, Message, kRoom)                                          \
    using Name##_mailbox = ::xbox360::usb::Mailbox<Driver, Message, kRoom>;                        \
    XBOX360_CALLBACK_AS(Name##_mailbox::Run, Name##_run);                                          \
    XBOX360_CONSTINIT Name##_mailbox Name(XBOX360_CALLBACK_AS_OF(Name##_mailbox::Run, Name##_run))

/* Defines `Name`, an Outlet of `Driver` with `kTransfers` transfers, at file scope. */
#define XBOX360_USB_OUTLET(Driver, Name, kTransfers)                                               \
    using Name##_outlet = ::xbox360::usb::Outlet<Driver, kTransfers>;                              \
    XBOX360_CALLBACK_AS(Name##_outlet::Run, Name##_run);                                           \
    XBOX360_CALLBACK_AS(Name##_outlet::Completed, Name##_completed);                               \
    XBOX360_CONSTINIT Name##_outlet Name(                                                          \
        XBOX360_CALLBACK_AS_OF(Name##_outlet::Run, Name##_run),                                    \
        XBOX360_CALLBACK_AS_OF(Name##_outlet::Completed, Name##_completed))

#endif
