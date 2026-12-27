/*
 * A driver that keeps the handles of a mailbox and an outlet over the removal of their device, or
 * mixes up its devices. The next device gets nothing of it, and the threads that send learn that
 * the device is gone.
 */

#include "simulation.h"

#include <xbox360/driver/usb_threads.hpp>

#include <string.h>

namespace usb = xbox360::usb;
using usb::OutletOutcome;
using usb::PostOutcome;
using usb::SendOutcome;
using xbox360::Move;

namespace {

void Check(bool Condition, const char *What) {
    if (!Condition) {
        SimulationFail("%s", What);
    }
}

/* What Add does with the endpoint of a device. */
enum class Way {
    Device,      /* it opens both, and the device has them */
    Keep,        /* it opens both and keeps them itself */
    KeepMailbox, /* it opens the mailbox and keeps it itself */
    KeepOutput,  /* it keeps the endpoint */
    TakeKept,    /* it opens the outlet with the endpoint that it kept */
} Now;

unsigned Heard; /* messages */

class Adapter {
public:
    static constexpr usb::Limits kLimits = {
        .Devices = DEVICES, .Transfers = 2, .TransferSize = 16};

    struct Device {
        usb::OpenMailbox<Adapter, ULONG, 2> Remote;
        usb::OpenOutlet<Adapter, 2> Frames;
    };

    NTSTATUS Load(HANDLE) { return STATUS_SUCCESS; }
    bool Supports(const usb::DeviceDescriptor &, const usb::InterfaceDescriptor &Interface) {
        return Interface && Interface.Protocol() != usb::ProtocolCode::Keyboard;
    }
    void Add(usb::Offer<Adapter> &Offer);
    void Completed(usb::Connection<Adapter> &, usb::Transfer<Adapter>, NTSTATUS) {
        SimulationFail("the driver gets a transfer of the outlet");
    }
    void Received(usb::Connection<Adapter> &, ULONG) { Heard++; }
    void SendFailed(usb::Connection<Adapter> &, NTSTATUS) {}
};

Adapter::Device Kept;
usb::Output<Adapter> KeptOutput;

} // namespace

XBOX360_USB_MAILBOX(Adapter, Remote, ULONG, 2);
XBOX360_USB_OUTLET(Adapter, Frames, 2);
XBOX360_USB_DRIVER(Adapter);
XBOX360_MODULE(Adapter);

namespace {

void Adapter::Add(usb::Offer<Adapter> &Offer) {
    auto Descriptor = Offer.FindEndpoint<usb::Out>(usb::TransferType::Interrupt);
    Device Opened;
    OutletOutcome Result;
    NTSTATUS Status;
    usb::Output<Adapter> Output = Offer.Open(Descriptor, Status);

    if (!Output) {
        return;
    }
    switch (Now) {
    case Way::Device:
        Opened.Remote = Remote.Open(Offer);
        Opened.Frames = Frames.Open(Offer, Move(Output), Result);
        break;
    case Way::Keep:
        Kept.Remote = Remote.Open(Offer);
        Kept.Frames = Frames.Open(Offer, Move(Output), Result);
        break;
    case Way::KeepMailbox:
        Kept.Remote = Remote.Open(Offer);
        break;
    case Way::KeepOutput:
        KeptOutput = Move(Output);
        break;
    case Way::TakeKept:
        Check(!Frames.Open(Offer, Move(KeptOutput), Result) &&
                  Result == OutletOutcome::OtherDevice && KeptOutput,
              "an outlet opens with the endpoint of another device");
        break;
    }
    Offer.Accept(Move(Opened.Remote), Move(Opened.Frames));
}

void CallQueued() {
    while (SimulationQueued() != 0) {
        SimulationCallQueued();
    }
}

void CheckKeptHandles(Way Keeps) {
    Now = Keeps;
    SimulationPlugIn();
    Now = Way::KeepOutput; /* the next device opens neither */
    SimulationFinish();

    /* The threads learn it with the first call at the latest. */
    Check(Remote.Post(1UL) != PostOutcome::Full && Frames.Send("a", 1) != SendOutcome::Full,
          "a mailbox or an outlet is full without a device");
    SimulationPlugIn();
    CallQueued();
    Check(Remote.Post(2UL) == PostOutcome::Closed, "a mailbox is open without its device");
    Check(Frames.Send("b", 1) == SendOutcome::Closed, "an outlet is open without its device");
    CallQueued();
    Check(Heard == 0 && SimulationTransfers() == 0, "the next device gets what is not for it");
    SimulationFinish();
    KeptOutput = {};
    Now = Way::Device;

    /* The place of the first device is not free before the handles are gone. */
    SimulationCheckRoom(DEVICES - 1);
    Kept.Remote = {};
    Kept.Frames = {};
    SimulationCheckRoom(DEVICES);
    SimulationPlugIn();
    Check(Remote.Post(3UL) == PostOutcome::Accepted && Frames.Send("c", 1) == SendOutcome::Accepted,
          "a device cannot open what another had");
    CallQueued();
    Check(Heard == 1 && SimulationTransfers() == 1, "a device does not get what is for it");
    Heard = 0;
    SimulationFinish();
}

bool IsSent(unsigned Index, const char *Text) {
    unsigned Length;
    const unsigned char *Data = SimulationSent(Index, &Length);

    return Length == strlen(Text) && memcmp(Data, Text, Length) == 0;
}

/* The endpoint has packets of 8 bytes. */
void CheckShortPackets() {
    static const char kZeros[16] = {};

    SimulationPlugIn();
    Check(Frames.SendShort("7 bytes", 7, '!') == SendOutcome::Accepted &&
              Frames.SendShort({{"8 by", 4}, {"tes.", 4}}, '!') == SendOutcome::Accepted,
          "an outlet takes no short data");
    CallQueued();
    Check(IsSent(0, "7 bytes") && IsSent(1, "8 bytes.!"), "the last packet is full, or has a pad");
    SimulationEndTransfer(0, 7);
    SimulationEndTransfer(0, 9);
    Check(Frames.SendShort("", 0, '!') == SendOutcome::NoData, "an outlet takes a pad alone");
    Check(Frames.SendShort(kZeros, 16, '!') == SendOutcome::TooLong,
          "the pad does not fit in the transfer");
    Check(Frames.Send(kZeros, 16) == SendOutcome::Accepted, "a full transfer is too long");
    SimulationFinish();
}

} // namespace

void SimulationCases() {
    CheckKeptHandles(Way::Keep);
    CheckKeptHandles(Way::KeepMailbox);
    CheckShortPackets();
}

/*
 * The endpoint of another device. The simulation plugs in one device at port 0, so this is in the
 * sequences, which have two.
 */
unsigned SimulationRequests() { return 1; }

void SimulationRequest(unsigned) {
    Now = KeptOutput ? Way::TakeKept : Way::KeepOutput;
}

void SimulationReset() {
    KeptOutput = {};
    Now = Way::Device;
}
