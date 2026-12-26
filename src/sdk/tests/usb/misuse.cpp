/*
 * What the types of <xbox360/driver/usb.hpp> forbid. The compiler checks each
 * comment (-verify): the error comes, and no other. Notes are not checked.
 */

#include <xbox360/driver/usb.hpp>

namespace usb = xbox360::usb;
using xbox360::Move;

namespace {

template <ULONG kSize> struct Driver {
    static constexpr usb::Limits kLimits = {1, 1, 1, kSize, true};

    struct Device {
        usb::Input<Driver> Input;
    };

    NTSTATUS Load();
    bool Supports(const usb::DeviceDescriptor &, const usb::InterfaceDescriptor &);
    void Add(usb::Offer<Driver> &);
    void Completed(usb::Connection<Driver> &, usb::Transfer<Driver>, NTSTATUS);
};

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
    static bool Prepare();
    static void Discard();
    static void Register();
};
BOOL Twice() { return xbox360::LoadModule<Small, Small>(); }
// expected-error@xbox360/driver/module.hpp:* {{a module lists a driver only once}}
