/*
 * What the types of <xbox360/driver/usb.hpp> forbid. The compiler checks each
 * comment (-verify): the error comes, and no other. Notes are not checked.
 */

#include <xbox360/driver/usb_threads.hpp>

namespace usb = xbox360::usb;
using xbox360::Move;

namespace {

template <ULONG kSize> struct Driver {
    static constexpr usb::Limits kLimits = {.Devices = 1, .TransferSize = kSize, .Control = true};

    struct Device {
        usb::Input<Driver> Input;
    };

    NTSTATUS Load(HANDLE);
    bool Supports(const usb::DeviceDescriptor &, const usb::InterfaceDescriptor &);
    void Add(usb::Offer<Driver> &);
    void Completed(usb::Connection<Driver> &, usb::Transfer<Driver>, NTSTATUS);
    void Received(usb::Connection<Driver> &, int);
    void SendFailed(usb::Connection<Driver> &, NTSTATUS);
};

struct Uncounted {
    static constexpr usb::Limits kLimits = {.Endpoints = 2};
};
ULONG Size = sizeof(usb::Host<Uncounted>); // expected-error@xbox360/driver/usb.hpp:* {{set Devices in kLimits}}

using Small = Driver<8>;
using Large = Driver<64>;

constexpr usb::Request kRequest = {usb::Request::Type::Standard, usb::Request::Recipient::Device,
                                   usb::RequestCode::GetDescriptor, 0, 0};

/* The handles of two drivers do not mix. */
void Mix(usb::Input<Large> &Input, usb::Output<Large> &Output, usb::Connection<Large> &Device,
         usb::Transfer<Small> Transfer, usb::Input<Small> Other) {
    Input.ReadPacket(Move(Transfer)); // expected-error {{no viable conversion}}
    Input.Read(Move(Transfer)); // expected-error {{no viable conversion}}
    (void)Output.Write(Move(Transfer)); // expected-error {{no viable conversion}}
    (void)Device.ControlOut(Move(Transfer), kRequest); // expected-error {{no viable conversion}}
    Input = Move(Other); // expected-error {{no viable overloaded '='}}
    Device->Input = Move(Other); // expected-error {{no viable overloaded '='}}
}

/* A handle has one owner, and only the header makes one. */
void Copy(const usb::Input<Large> &Input, const usb::Transfer<Large> &Transfer,
          xbox360::usb::detail::TransferBlock *Block) {
    usb::Input<Large> SecondInput = Input; // expected-error {{implicitly-deleted copy constructor}}
    usb::Transfer<Large> SecondTransfer = Transfer; // expected-error {{implicitly-deleted copy constructor}}
    usb::Transfer<Large> Made(Block); // expected-error {{private constructor}}
}

/* A descriptor of the kernel does not get into a device object. */
struct Keeps {
    usb::EndpointDescriptor<usb::In> Descriptor;
};
void Keep(usb::Offer<Large> &Offer) {
    auto Descriptor = Offer.FindEndpoint<usb::In>(usb::TransferType::Bulk);
    Keeps Kept = {Descriptor}; // expected-error {{implicitly-deleted copy constructor}}
}

/* What a driver gives to other threads has one place, and belongs to one driver. */
void Share(usb::Offer<Small> &Offer, usb::Mailbox<Large, int, 4> &Commands,
           usb::Outlet<Large, 1> &Frames, usb::Output<Small> Other, usb::Timer<Large> &Clock) {
    usb::OutletOutcome Result;
    usb::Mailbox<Large, int, 4> SecondMailbox = Commands; // expected-error {{implicitly-deleted copy constructor}}
    usb::Outlet<Large, 1> SecondOutlet = Frames; // expected-error {{implicitly-deleted copy constructor}}
    usb::Timer<Large> SecondTimer = Clock; // expected-error {{implicitly-deleted copy constructor}}
    (void)Commands.Open(Offer); // expected-error@xbox360/driver/usb_threads.hpp:* {{no matching function for call to 'DeviceOf'}}
    (void)Frames.Open(Offer, Move(Other), Result); // expected-error {{no matching member function for call to 'Open'}}
}

/* A driver that did not ask for timers has none, and an outlet has at most all transfers. */
void Exceed(usb::Connection<Large> &Device, usb::Outlet<Large, 2> &Frames,
            usb::Output<Large> Endpoint) {
    usb::OutletOutcome Result;
    (void)Device.TakeTimer(); // expected-error@xbox360/driver/usb.hpp:* {{set Timers in kLimits}} expected-error@xbox360/driver/usb.hpp:* {{no member named 'Blocks'}}
    (void)Frames.Open(Device, Move(Endpoint), Result); // expected-error@xbox360/driver/usb_threads.hpp:* {{an outlet needs as many transfers}}
}

/* An offer and a connection stay where they are. */
void Take(usb::Offer<Large> &Offer, usb::Connection<Large> &Device) {
    usb::Offer<Large> TakenOffer = Offer; // expected-error {{implicitly-deleted copy constructor}}
    usb::Connection<Large> TakenDevice = Move(Device); // expected-error {{implicitly-deleted copy constructor}}
}

} // namespace

/* Entries of member functions, with every qualifier and up to eight arguments. */
struct Worker {
    ULONG Run(ULONG);
    ULONG Read(ULONG) const;
    ULONG Step(ULONG) noexcept;
    ULONG Peek(ULONG) const noexcept;
    ULONG Many(int, int, int, int, int, int, int, int);
};
XBOX360_CALLBACK_AS(xbox360::MethodEntry<&Worker::Run>::Call, WorkerRun);
XBOX360_CALLBACK_AS(xbox360::MethodEntry<&Worker::Read>::Call, WorkerRead);
XBOX360_CALLBACK_AS(xbox360::MethodEntry<&Worker::Step>::Call, WorkerStep);
XBOX360_CALLBACK_AS(xbox360::MethodEntry<&Worker::Peek>::Call, WorkerPeek);
XBOX360_CALLBACK_AS(xbox360::MethodEntry<&Worker::Many>::Call, WorkerMany);
// expected-error@xbox360/driver/module.hpp:* {{a callback has at most 8 arguments}}

/* A module lists a driver once. */
template <> struct xbox360::Registration<Small> {
    static bool Prepare(HANDLE);
    static void Discard();
    static void Register();
};
BOOL Twice() { return xbox360::LoadModule<Small, Small>(nullptr); }
// expected-error@xbox360/driver/module.hpp:* {{a module lists a driver only once}}
