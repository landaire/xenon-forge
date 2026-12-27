/*
 * Timers of a device, in every order of the kernel's calls (simulation.c). The driver remembers for
 * each timer when it has to expire, and fails when it does early, twice, or after a stop.
 */

#include "simulation.h"

#include <xbox360/driver/usb.hpp>

namespace usb = xbox360::usb;
using xbox360::Move;

namespace {

constexpr usb::Milliseconds kShort = {1};
constexpr usb::Milliseconds kLong = {5};

unsigned Expirations;
bool Keeps; /* the driver keeps a timer over the removal of the device */

class Blinker {
public:
    static constexpr usb::Limits kLimits = {.Devices = DEVICES, .TransferSize = 8, .Timers = 2};
    /* The answers of Completed and Expired. */
    static constexpr unsigned kStartAgain = 2;
    static constexpr unsigned kStopOther = 2;

    /* A timer, and when it is to expire by the calls of the driver. */
    struct Tracked {
        usb::Timer<Blinker> Timer;
        unsigned long long Due = 0;

        void Start(usb::Milliseconds After) {
            Timer.Start(After);
            Due = SimulationTime() + After.Count * 10000ULL;
            if (!Timer.IsRunning()) {
                SimulationFail("a timer that was started does not run");
            }
        }
        void Stop() {
            Timer.Stop();
            Due = 0;
            if (Timer.IsRunning()) {
                SimulationFail("a timer that was stopped runs");
            }
        }
    };

    struct Device {
        usb::Input<Blinker> Input;
        Tracked Timers[2] = {};
    };
    static usb::Timer<Blinker> Kept;

    NTSTATUS Load(HANDLE) { return STATUS_SUCCESS; }

    bool Supports(const usb::DeviceDescriptor &, const usb::InterfaceDescriptor &Interface) {
        return static_cast<bool>(Interface);
    }

    void Add(usb::Offer<Blinker> &Offer) {
        Tracked First = {Offer.TakeTimer()};
        Tracked Second = {Offer.TakeTimer()};

        if (!First.Timer || !Second.Timer || First.Timer.Id() == Second.Timer.Id() ||
            Offer.TakeTimer()) {
            SimulationFail("a device has not its two timers");
        }
        First.Start(kShort);
        Second.Start(kLong);

        auto Descriptor = Offer.FindEndpoint<usb::In>(usb::TransferType::Interrupt);
        NTSTATUS Status;
        usb::Input<Blinker> Input = Offer.Open(Descriptor, Status);

        /* A device that is refused stops its timers while they run. */
        if (Input) {
            Input.ReadPacket(Offer.TakeTransfer());
            usb::Connection<Blinker> &Device = Offer.Accept(Move(Input));

            if (Keeps) {
                Second.Stop();
                Kept = Move(Second.Timer);
                return;
            }
            Device->Timers[0] = Move(First);
            Device->Timers[1] = Move(Second);
        }
    }

    void Completed(usb::Connection<Blinker> &Device, usb::Transfer<Blinker> Transfer, NTSTATUS) {
        Tracked &Second = Device->Timers[1];

        switch (SimulationChoose(5)) {
        case 0:
            break;
        case 1:
            Second.Stop();
            break;
        case kStartAgain:
            if (Second.Timer) {
                Second.Start(kLong);
            }
            break;
        case 3:
            Second = {};
            UseEmpty(Second.Timer);
            break;
        default: /* gives it back and takes it again */
            Second = {};
            Second.Timer = Device.TakeTimer();
            Second.Start(kShort);
            break;
        }
        Device->Input.Reset();
        Device->Input.ReadPacket(Move(Transfer));
    }

    void Expired(usb::Connection<Blinker> &Device, usb::TimerId Id) {
        unsigned Index = Device->Timers[1].Timer.Id() == Id;
        Tracked &Ended = Device->Timers[Index];

        Expirations++;
        if (Ended.Timer.Id() != Id || Ended.Due == 0) {
            SimulationFail("a timer that was stopped expires");
        }
        if (SimulationTime() < Ended.Due) {
            SimulationFail("a timer expires early");
        }
        if (Ended.Timer.IsRunning()) {
            SimulationFail("a timer that has expired runs");
        }
        Ended.Due = 0;
        switch (SimulationChoose(3)) {
        case 0:
            break;
        case 1:
            Ended.Start(kShort);
            break;
        default:
            Device->Timers[1 - Index].Stop();
            break;
        }
    }

private:
    static void UseEmpty(usb::Timer<Blinker> &Empty) {
        Empty.Start(kShort);
        Empty.Stop();
        if (Empty || Empty.IsRunning() || Empty.Id() != usb::TimerId::None) {
            SimulationFail("an empty handle has a timer");
        }
    }
};

usb::Timer<Blinker> Blinker::Kept;

/* Checks how many timers the driver heard of since the last time. */
void CheckExpirations(unsigned Count, const char *When) {
    if (Expirations != Count) {
        SimulationFail("%u instead of %u timers expire %s", Expirations, Count, When);
    }
    Expirations = 0;
}

} // namespace

void SimulationCases() {
    Expirations = 0;

    SimulationPlugIn();
    if (SimulationTimers() != 2) {
        SimulationFail("the timers are not set");
    }
    SimulationExpireLater(1);
    SimulationChooseNext(Blinker::kStopOther);
    SimulationExpire(0);
    CheckExpirations(1, "when both are due");
    SimulationCallDue(0);
    CheckExpirations(0, "after the other has stopped them");
    SimulationFinish();

    SimulationPlugIn();
    SimulationExpireLater(1);
    SimulationChooseNext(Blinker::kStartAgain);
    SimulationEndTransfer(0, 8);
    SimulationCallDue(0);
    CheckExpirations(0, "by a call from before the second start");
    SimulationExpire(1);
    CheckExpirations(1, "after the second start");
    SimulationFinish();

    /* The timers still run while the kernel closes the endpoint. */
    SimulationPlugIn();
    SimulationUnplug();
    SimulationExpire(0);
    CheckExpirations(0, "for a device that is removed");
    SimulationFinish();

    SimulationPlugIn();
    SimulationExpireLater(0);
    SimulationUnplug();
    SimulationEndCloses();
    SimulationPlugIn();
    SimulationCallDue(0);
    CheckExpirations(0, "for the next device in the same place");
    SimulationExpire(0);
    CheckExpirations(1, "of the next device");
    SimulationFinish();

    /* The place of a device is not used again while the driver has a timer of it. */
    Keeps = true;
    SimulationPlugIn();
    Keeps = false;
    SimulationFinish();
    SimulationCheckRoom(DEVICES - 1);
    Blinker::Kept = {};
    SimulationCheckRoom(DEVICES);
}

XBOX360_USB_DRIVER(Blinker);
XBOX360_MODULE(Blinker);
