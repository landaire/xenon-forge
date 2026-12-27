/*
 * What other threads give a device: messages through a mailbox, and data through an outlet.
 * Everything that was accepted comes once and in its order, or its device is gone, and nothing
 * comes to the next device.
 */

#include "simulation.h"

#include <xbox360/driver/usb_threads.hpp>

#include <pthread.h>
#include <sched.h>
#include <string.h>

namespace usb = xbox360::usb;
using usb::PostOutcome;
using usb::SendOutcome;
using xbox360::Move;

namespace {

constexpr ULONG kRoom = 3;
constexpr ULONG kFrames = 2;

/* Of a message that can come to any device, and the number of one that the driver posts. */
constexpr int kAny = -1;
constexpr int kOwn = 0;

int Commands;   /* that are not destroyed */
int Generation; /* of the device that has the mailbox open */

/* Counted, to see that each one is destroyed once. */
class Command {
public:
    explicit Command(int Value, int For) : Number(Value), Device(For) { Count(1); }
    explicit Command(int Value) : Command(Value, Generation) {}
    Command(Command &&Other) noexcept : Number(Other.Number), Device(Other.Device) {
        Other.Number = kMoved;
        Count(1);
    }
    ~Command() {
        SimulationCheckUnlocked();
        Count(-1);
    }

    static constexpr int kMoved = -2;
    int Number;
    int Device;

private:
    static void Count(int By) { __atomic_fetch_add(&Commands, By, __ATOMIC_RELAXED); }
};

struct Heard {
    int Numbers[64];
    unsigned Count;
    unsigned Failures;
    unsigned Completions;
    unsigned Free; /* transfers after the driver has closed the outlet */
} Now;

bool Chooses;     /* Received does one thing after the other */
bool SendsItself; /* the driver opens the outlet, closes it, and sends */

class Adapter {
public:
    static constexpr usb::Limits kLimits = {
        .Devices = DEVICES, .Endpoints = 2, .Transfers = 3, .TransferSize = 8};

    using Mailbox = usb::OpenMailbox<Adapter, Command, kRoom>;
    using Outlet = usb::OpenOutlet<Adapter, kFrames>;

    struct Device {
        Mailbox Remote; /* empty for a device that came while another had it open */
        Outlet Frames;
        usb::Output<Adapter> Own; /* for the transfers of the driver itself */
        int Number;
        USB_ENDPOINT_DESCRIPTOR Descriptor; /* to open the endpoint again */
    };

    NTSTATUS Load(HANDLE) { return STATUS_SUCCESS; }

    bool Supports(const usb::DeviceDescriptor &, const usb::InterfaceDescriptor &Interface) {
        return Interface && Interface.Protocol() != usb::ProtocolCode::Keyboard;
    }

    void Add(usb::Offer<Adapter> &Offer);
    void Completed(usb::Connection<Adapter> &, usb::Transfer<Adapter>, NTSTATUS) {
        if (!SendsItself) {
            SimulationFail("the driver gets a transfer of the outlet");
        }
        Now.Completions++;
    }
    void Received(usb::Connection<Adapter> &Device, Command Message);
    void SendFailed(usb::Connection<Adapter> &Device, NTSTATUS Status);
};

} // namespace

XBOX360_USB_MAILBOX(Adapter, Remote, Command, 3);
XBOX360_USB_OUTLET(Adapter, Frames, 2);

namespace {

void Adapter::Add(usb::Offer<Adapter> &Offer) {
    auto Descriptor = Offer.FindEndpoint<usb::Out>(usb::TransferType::Interrupt);
    usb::OutletOutcome Result;
    NTSTATUS Status;
    usb::Output<Adapter> Output = Offer.Open(Descriptor, Status);

    if (Frames.Open(Offer, usb::Output<Adapter>(), Result) || Result != usb::OutletOutcome::Empty) {
        SimulationFail("an outlet without an endpoint");
    }
    if (!Output) {
        return;
    }
    {
        /* With one transfer left there are not enough. */
        usb::Transfer<Adapter> First = Offer.TakeTransfer();
        usb::Transfer<Adapter> Second = Offer.TakeTransfer();

        if (Frames.Open(Offer, Move(Output), Result) || !Output || !First || !Second ||
            (Result != usb::OutletOutcome::NoFreeTransfers &&
             Result != usb::OutletOutcome::InUse)) {
            SimulationFail("an outlet with transfers that the driver has");
        }
    }
    Outlet Sending = Frames.Open(Offer, Move(Output), Result);

    if (static_cast<bool>(Sending) != (Result == usb::OutletOutcome::Opened) ||
        static_cast<bool>(Output) == static_cast<bool>(Sending)) {
        SimulationFail("an outlet has no endpoint, or the endpoint has two owners");
    }
    if (SendsItself) {
        Sending = {};
        Output = Offer.Open(Descriptor, Status);
        for (ULONG Index = 0; Index < kLimits.Transfers; Index++) {
            usb::Transfer<Adapter> Transfer = Offer.TakeTransfer();

            if (!Transfer.SetLength(1) || Output.Write(Move(Transfer)) != usb::Outcome::Started) {
                SimulationFail("a transfer of a closed outlet is not free");
            }
        }
    }
    Mailbox Listening = Remote.Open(Offer);

    if (Listening) {
        if (Remote.Open(Offer)) {
            SimulationFail("a mailbox is open twice");
        }
        Generation++;
    }
    Offer.Accept(Move(Listening), Move(Sending), Move(Output), Generation, *Descriptor);
}

void Adapter::Received(usb::Connection<Adapter> &Device, Command Message) {
    SimulationCheckUnlocked();
    if (!Device->Remote || (Message.Device != kAny && Message.Device != Device->Number)) {
        SimulationFail("a message for another device");
    }
    if (Message.Number == kOwn) {
        return;
    }
    Now.Numbers[Now.Count++ % 64] = Message.Number;
    if (!Chooses) {
        return;
    }
    switch (SimulationChoose(4)) {
    case 0:
        break;
    case 1:
        Device->Remote = {};
        break;
    case 2:
        Device->Frames = {};
        break;
    default: /* it waits for the next call */
        (void)Remote.Post(Command(kOwn));
        break;
    }
}

void Adapter::SendFailed(usb::Connection<Adapter> &Device, NTSTATUS Status) {
    SimulationCheckUnlocked();
    if (NT_SUCCESS(Status)) {
        SimulationFail("a failure without an error");
    }
    Now.Failures++;
    if (SimulationChoose(2) == 0) {
        Device->Frames.Endpoint().Reset();
        return;
    }
    Device->Frames = {};

    Now.Free = 0;
    {
        usb::Transfer<Adapter> Taken[kLimits.Transfers];

        for (usb::Transfer<Adapter> &Next : Taken) {
            Next = Device.TakeTransfer();
            Now.Free += static_cast<bool>(Next);
        }
    }

    /* It opens again at once, unless the kernel still has a transfer. */
    usb::Output<Adapter> Again =
        Device.Open(usb::EndpointDescriptor<usb::Out>(&Device->Descriptor), Status);
    usb::OutletOutcome Result;

    if (Again) {
        Device->Frames = Frames.Open(Device, Move(Again), Result);
        if (static_cast<bool>(Device->Frames) != (Now.Free == kLimits.Transfers)) {
            SimulationFail("an outlet opens while a transfer runs, or not after the last");
        }
    }
}

void Check(bool Condition, const char *What) {
    if (!Condition) {
        SimulationFail("%s", What);
    }
}

bool HeardOnly(int First, int Count) {
    bool Right = Now.Count == static_cast<unsigned>(Count);

    for (int Index = 0; Index < Count; Index++) {
        Right = Right && Now.Numbers[Index] == First + Index;
    }
    Now.Count = 0;
    return Right;
}

bool IsSent(unsigned Index, const char *Text) {
    unsigned Length;
    const unsigned char *Data = SimulationSent(Index, &Length);

    return Length == strlen(Text) && memcmp(Data, Text, Length) == 0;
}

SendOutcome Send(const char *Text) { return Frames.Send(Text, strlen(Text)); }

void CheckMessages() {
    Command Kept(9);

    Check(Remote.Post(Move(Kept)) == PostOutcome::Closed && Kept.Number == 9,
          "a closed mailbox takes a message");
    SimulationPlugIn();
    for (int Number = 1; Number <= 3; Number++) {
        Check(Remote.Post(Command(Number)) == PostOutcome::Accepted, "a mailbox takes no message");
    }
    Check(Remote.Post(Move(Kept)) == PostOutcome::Full && Kept.Number == 9,
          "a full mailbox takes a message");
    Check(SimulationQueued() == 1, "one call for all messages");
    SimulationCallQueued();
    Check(HeardOnly(1, 3), "the messages do not come in their order");

    /* What waits when the device goes is dropped, also for the next one. */
    Check(Remote.Post(Command(4)) == PostOutcome::Accepted, "an empty mailbox takes no message");
    SimulationUnplug();
    SimulationEndCloses();
    Check(Commands == 1, "a message is left after its device");
    Check(Remote.Post(Command(5)) == PostOutcome::Closed, "a mailbox is open without a device");
    SimulationPlugIn();
    Check(Remote.Post(Command(6)) == PostOutcome::Accepted, "the next device gets no message");
    SimulationCallQueued();
    Check(HeardOnly(6, 1), "a message for the last device");
    SimulationFinish();
}

void CheckFrames() {
    static const char kZeros[9] = {};

    Check(Send("a") == SendOutcome::Closed, "a closed outlet takes data");
    SimulationPlugIn();
    Check(Send("") == SendOutcome::NoData, "an outlet takes nothing");
    Check(Frames.Send({{nullptr, 0}, {kZeros, 0}}) == SendOutcome::NoData,
          "an outlet takes empty parts");
    Check(Frames.Send(kZeros, 9) == SendOutcome::TooLong, "an outlet takes too much");
    Check(Frames.Send({{kZeros, 8}, {kZeros, 1}}) == SendOutcome::TooLong,
          "an outlet takes parts that are too long");
    Check(Frames.Send({{kZeros, 8}, {kZeros, 0xFFFFFFF9}}) == SendOutcome::TooLong,
          "the length of two parts overflows");

    Check(Frames.Send({{"abc", 3}, {nullptr, 0}, {"d", 1}}) == SendOutcome::Accepted,
          "an outlet takes no parts");
    Check(Send("full one") == SendOutcome::Accepted, "an outlet takes no second frame");
    Check(Send("x") == SendOutcome::Full, "a full outlet takes data");
    SimulationCallQueued();
    Check(IsSent(0, "abcd") && IsSent(1, "full one"), "other data is sent");

    /* The place of a frame is free when the device has it. */
    Check(Send("x") == SendOutcome::Full, "a frame that is sent has no place any more");
    SimulationEndTransfer(0, 4);
    Check(Send("e") == SendOutcome::Accepted, "the place of a frame is not free");
    SimulationCallQueued();
    Check(IsSent(1, "e"), "the place of a frame has other data");

    /* The driver hears of a failure, and can go on. */
    SimulationFailTransfer(0);
    Check(Now.Failures == 1, "the driver does not hear of a failure");
    SimulationEndTransfer(0, 1);
    Check(Send("f") == SendOutcome::Accepted, "an outlet does not go on after a failure");
    SimulationCallQueued();
    Check(IsSent(0, "f"), "a frame after a failure is not sent");

    /* Or it closes the outlet. What runs is cancelled, and belongs to the kernel until then. */
    Check(Send("g") == SendOutcome::Accepted, "an outlet takes no second frame");
    SimulationCallQueued();
    Check(SimulationTransfers() == 2, "two frames do not run together");
    SimulationChooseNext(1);
    SimulationFailTransfer(0);
    Check(Now.Free == 2, "a transfer that runs is free, or one that has ended is not");
    Check(Send("h") == SendOutcome::Closed, "a closed outlet takes data");
    SimulationFinish();

    /* The next device can open it, and what waits when it goes is not sent. */
    SimulationPlugIn();
    Check(Send("i") == SendOutcome::Accepted, "an outlet does not open again");
    SimulationUnplug();
    SimulationCallQueued();
    Check(SimulationTransfers() == 0, "a frame is sent to a device that is removed");
    SimulationFinish();
    SimulationPlugIn();
    Check(Send("j") == SendOutcome::Accepted, "an outlet does not open again");
    SimulationUnplug();
    SimulationEndCloses();
    SimulationPlugIn();
    SimulationCallQueued();
    Check(SimulationTransfers() == 0, "a frame for the last device is sent to the next");
    SimulationFinish();

    /* The transfers are the driver's again after the outlet. */
    SendsItself = true;
    SimulationPlugIn();
    for (unsigned Index = 0; Index < Adapter::kLimits.Transfers; Index++) {
        SimulationEndTransfer(0, 1);
    }
    Check(Now.Completions == Adapter::kLimits.Transfers, "the driver does not get its transfers");
    SimulationFinish();
    SendsItself = false;
}

bool Done;

void *GiveMuch(void *First) {
    int Number = *static_cast<int *>(First);

    while (!__atomic_load_n(&Done, __ATOMIC_RELAXED)) {
        unsigned char Frame[3];

        memset(Frame, Number, sizeof(Frame));
        (void)Remote.Post(Command(Number, kAny));
        (void)Frames.Send(Frame, sizeof(Frame));
        Number++;
        sched_yield();
    }
    return nullptr;
}

/* Other threads post and send while the device comes and goes. */
void CheckThreads() {
    int First[2] = {100, 200};
    pthread_t Threads[2];

    for (int Index = 0; Index < 2; Index++) {
        Check(pthread_create(&Threads[Index], nullptr, GiveMuch, &First[Index]) == 0, "no thread");
    }
    for (int Round = 0; Round < 2000; Round++) {
        SimulationPlugIn();
        for (int Step = 0; Step < 3; Step++) {
            if (SimulationQueued() != 0) {
                SimulationCallQueued();
            }
            if (SimulationTransfers() != 0) {
                unsigned Length;
                const unsigned char *Frame = SimulationSent(0, &Length);

                Check(Length == 3 && Frame[0] == Frame[1] && Frame[0] == Frame[2],
                      "a frame of two threads");
                SimulationEndTransfer(0, 3);
            }
        }
        SimulationFinish();
    }
    __atomic_store_n(&Done, true, __ATOMIC_RELAXED);
    for (pthread_t Thread : Threads) {
        pthread_join(Thread, nullptr);
    }
}

int Next; /* the number of the next message */

} // namespace

void SimulationCases() {
    CheckMessages();
    CheckFrames();
    CheckThreads();
    SimulationFinish();
    Check(Commands == 0, "a message was not destroyed");
    Now = {};
    Next = 0;
    Chooses = true;
}

unsigned SimulationRequests() { return 2; }

void SimulationRequest(unsigned Request) {
    unsigned char Frame[5];

    Next++;
    if (Request == 0) {
        (void)Remote.Post(Command(Next));
    } else {
        memset(Frame, Next, sizeof(Frame));
        (void)Frames.Send(Frame, sizeof(Frame));
    }
}

void SimulationReset() {
    for (unsigned Index = 1; Index < Now.Count; Index++) {
        Check(Now.Numbers[Index - 1] < Now.Numbers[Index], "messages change their order");
    }
    Check(Commands == 0, "a message was not destroyed");
    Now.Count = 0;
    Next = 0;
}

XBOX360_USB_DRIVER(Adapter);
XBOX360_MODULE(Adapter);
