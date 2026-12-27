/* A lock that owns what it protects, for code that several threads run. */

#ifndef XBOX360_DRIVER_LOCK_HPP
#define XBOX360_DRIVER_LOCK_HPP

#include <xbox360/driver/module.hpp>

namespace xbox360 {

template <typename Type> class Locked;

/*
 * A value that one thread at a time may use, through what Enter returns.
 *
 * Only for code below DISPATCH_LEVEL, because Enter waits. The routines of a USB driver run at
 * DISPATCH_LEVEL and cannot use it.
 */
template <typename Type> class Lock : Pinned {
public:
    template <typename... Arguments>
    explicit Lock(Arguments &&...Values) : Value{static_cast<Arguments &&>(Values)...} {
        RtlInitializeCriticalSection(&Section);
    }

    /* Waits for the other threads. A thread that has the lock may enter again. */
    [[nodiscard]] Locked<Type> Enter() const { return Locked<Type>(*this); }

private:
    friend class Locked<Type>;

    mutable RTL_CRITICAL_SECTION Section;
    mutable Type Value;
};

/* The value of a lock, for as long as this exists. */
template <typename Type> class Locked : Pinned {
public:
    XBOX360_DRIVER_CODE ~Locked() {
        RtlLeaveCriticalSection(&Owner.Section);
        KeLeaveCriticalRegion();
    }

    Type *operator->() const { return &Owner.Value; }
    Type &operator*() const { return Owner.Value; }

private:
    friend class Lock<Type>;

    /* The critical region: a thread that has a lock is not to be suspended or ended. */
    XBOX360_DRIVER_CODE explicit Locked(const Lock<Type> &Entered) : Owner(Entered) {
        KeEnterCriticalRegion();
        RtlEnterCriticalSection(&Owner.Section);
    }

    const Lock<Type> &Owner;
};

} // namespace xbox360

#endif
