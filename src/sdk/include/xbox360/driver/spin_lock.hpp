/* A lock that owns what it protects, for code at DISPATCH_LEVEL, such as the routines of drivers. */

#ifndef XBOX360_DRIVER_SPIN_LOCK_HPP
#define XBOX360_DRIVER_SPIN_LOCK_HPP

#include <xbox360/driver/module.hpp>

namespace xbox360 {

namespace detail {

/* Has a lock for all hardware threads. The others spin, so it is for no more than a copy. */
class SpinLocked : Pinned {
public:
    explicit SpinLocked(KSPIN_LOCK &Taken) : Lock(&Taken), Level(KfAcquireSpinLock(&Taken)) {}
    ~SpinLocked() { KfReleaseSpinLock(Lock, Level); }

private:
    PKSPIN_LOCK Lock;
    KIRQL Level; /* that of the thread before */
};

} // namespace detail

/*
 * A value for all hardware threads, also at DISPATCH_LEVEL, where a Lock (lock.hpp) cannot be used.
 * The others spin until the owner is done, so it does no more than a copy meanwhile.
 *
 * It is for a static, which needs no code before the module loads:
 *
 *     XBOX360_CONSTINIT SpinLock<Lines> Waiting;
 *
 *     ULONG Count = Waiting.With([](Lines &Value) { return Value.Count; });
 */
template <typename Type> class SpinLock : Pinned {
public:
    template <typename... Arguments>
    constexpr explicit SpinLock(Arguments &&...Values)
        : Value{static_cast<Arguments &&>(Values)...} {}

    /*
     * Calls the function with the value, at DISPATCH_LEVEL, and returns its result. The function
     * must not wait or keep the reference, and the same lock in it is never free.
     */
    template <typename Function> auto With(Function Work) {
        detail::SpinLocked Held(Word);

        return Work(Value);
    }

private:
    KSPIN_LOCK Word = 0;
    Type Value;
};

} // namespace xbox360

#endif
