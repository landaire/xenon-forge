/*
 * A module with two drivers, whose buffers have different sizes, in every order
 * of the kernel's calls (simulation.c). The larger ones take requests, up to the
 * most that the kernel can send.
 */

#include "simulation.h"

#include <xbox360/driver/usb.hpp>

namespace usb = xbox360::usb;
using xbox360::Move;

namespace {

/* Reads the reports of the interfaces with this protocol. */
template <usb::ProtocolCode kProtocol, usb::TransferType kType, ULONG kSize> class Reader {
public:
    static constexpr usb::Limits kLimits = {
        .Devices = DEVICES, .Transfers = 2, .TransferSize = kSize, .Control = true};

    struct Device {
        usb::Input<Reader> Input;
        usb::ProtocolCode Protocol; /* tells the objects of the two drivers apart */
        const ULONG Size;           /* constant, though the place is used again */
    };

    NTSTATUS Load(HANDLE) { return STATUS_SUCCESS; }

    bool Supports(const usb::DeviceDescriptor &, const usb::InterfaceDescriptor &Interface) {
        return Interface && Interface.Protocol() == kProtocol;
    }

    void Add(usb::Offer<Reader> &Offer) {
        auto Descriptor = Offer.template FindEndpoint<usb::In>(kType);
        NTSTATUS Status;
        usb::Input<Reader> Input = Offer.Open(Descriptor, Status);

        if (!Input) {
            return;
        }
        Input.ReadPacket(Offer.TakeTransfer());
        usb::Transfer<Reader> Transfer = Offer.TakeTransfer();

        Ask(Offer.Accept(Move(Input), kProtocol, kSize), Move(Transfer));
    }

    void Completed(usb::Connection<Reader> &Device, usb::Transfer<Reader> Transfer,
                   NTSTATUS Status) {
        if (Device->Protocol != kProtocol || Device->Size != kSize ||
            Transfer.Capacity() != kSize) {
            SimulationFail("a transfer came back to another driver");
        }
        if (NT_SUCCESS(Status)) {
            Device->Input.ReadPacket(Move(Transfer));
        }
    }

private:
    /* One byte more than a request can have is refused, and what fits is sent. */
    static void Ask(usb::Connection<Reader> &Device, usb::Transfer<Reader> Transfer) {
        constexpr usb::Request kSetup = {usb::Request::Type::Vendor,
                                         usb::Request::Recipient::Device, usb::RequestCode{1}, 0,
                                         0};
        constexpr ULONG kMost = kSize < 0x4000 ? kSize : 0x4000;

        if (Device.ControlIn(Move(Transfer), kSetup, kMost + 1) != usb::Outcome::TooLong ||
            !Transfer) {
            SimulationFail("a request that is too long was not refused");
        }
        if (kMost < kSize && (!Transfer.SetLength(kMost + 1) ||
                              Device.ControlOut(Move(Transfer), kSetup) != usb::Outcome::TooLong)) {
            SimulationFail("a request with too much data was not refused");
        }
        if (Device.ControlIn(Move(Transfer), kSetup, kMost) != usb::Outcome::Started) {
            SimulationFail("a request was not sent");
        }
    }
};

using Keyboards = Reader<usb::ProtocolCode::Keyboard, usb::TransferType::Bulk, 8>;
/* The second buffer does not start at the begin of a page. */
using Gamepads = Reader<usb::ProtocolCode{0}, usb::TransferType::Interrupt, 0x5004>;

} // namespace

XBOX360_USB_DRIVER(Keyboards);
XBOX360_USB_DRIVER(Gamepads);
XBOX360_MODULE(Keyboards, Gamepads);
