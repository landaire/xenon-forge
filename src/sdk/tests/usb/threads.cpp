/*
 * The threads of a module start only once nothing can unload it any more, whatever their place in
 * the list, and share its state through a spin lock.
 */

#include <xbox360/driver/spin_lock.hpp>
#include <xbox360/driver/thread.hpp>
#include <xbox360/driver/usb.hpp>

#include "simulation.h"

namespace usb = xbox360::usb;

namespace {

struct Runs {
    ULONG Early = 0;
    ULONG Late = 0;
};
XBOX360_CONSTINIT xbox360::SpinLock<Runs> Counted;

class Early {
public:
    static constexpr xbox360::ThreadClass kClass = xbox360::ThreadClass::High;

    static void Run() {
        Counted.With([](Runs &Value) { Value.Early++; });
    }
};

class Late {
public:
    static void Run() {
        Counted.With([](Runs &Value) { Value.Late++; });
    }
};

/* Its first registration fails, as that of a filter without the addition of XAM. */
class Filter {};

class Gamepads {
public:
    static constexpr usb::Limits kLimits = {.Devices = 1};

    struct Device {};

    NTSTATUS Load(HANDLE) { return STATUS_SUCCESS; }
    bool Supports(const usb::DeviceDescriptor &, const usb::InterfaceDescriptor &Interface) {
        return static_cast<bool>(Interface);
    }
    void Add(usb::Offer<Gamepads> &Offer) { Offer.Accept(); }
    void Completed(usb::Connection<Gamepads> &, usb::Transfer<Gamepads>, NTSTATUS) {}
};

} // namespace

template <> struct xbox360::Registration<Filter> {
    static bool Prepare(HANDLE) { return true; }
    static void Discard() {}
    static bool Register() {
        static bool Asked;
        bool Works = Asked;

        Asked = true;
        return Works;
    }
};

XBOX360_THREAD(Early);
XBOX360_THREAD(Late);
XBOX360_USB_DRIVER(Gamepads);
XBOX360_MODULE(Early, Filter, Gamepads, Late);

void SimulationCases() {
    if (SimulationThreads() != 2 ||
        SimulationThreadFlags(0) != (EX_CREATE_FLAG_SYSTEM | EX_CREATE_FLAG_PRIORITY_CLASS_HIGH) ||
        SimulationThreadFlags(1) != EX_CREATE_FLAG_SYSTEM) {
        SimulationFail("the module has not its two threads");
    }
    SimulationRunThread(0);
    SimulationRunThread(1);
    SimulationCheckUnlocked();
    if (Counted.With([](Runs &Value) { return Value.Early != 1 || Value.Late != 1; })) {
        SimulationFail("a thread did not do its work");
    }
}
