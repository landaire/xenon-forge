/*
 * Modules in C++: the parts that every kind of driver uses. A driver of a
 * module includes the header of its kind, such as <xbox360/driver/usb.hpp>.
 *
 * The headers need no runtime library, exceptions or RTTI.
 */

#ifndef XBOX360_DRIVER_MODULE_HPP
#define XBOX360_DRIVER_MODULE_HPP

#include <xbox360/callback.h>
#include <xbox360/xboxkrnl.h>
#include <xbox360/xboxkrnl/ntstatus.h>

/* Functions of these headers are as small as possible, also in a module compiled for speed. */
#define XBOX360_DRIVER_CODE __attribute__((minsize))

/*
 * Before a static that must have its value when the module loads. With a constructor that would
 * have to run, it does not compile. It is `constinit`, also before C++20.
 */
#if __cplusplus >= 202002L
#define XBOX360_CONSTINIT constinit
#elif defined(__clang__)
#define XBOX360_CONSTINIT [[clang::require_constant_initialization]]
#else
#define XBOX360_CONSTINIT __constinit
#endif

namespace xbox360 {

namespace detail {

template <typename Type> struct RemoveReference {
    using Result = Type;
};
template <typename Type> struct RemoveReference<Type &> {
    using Result = Type;
};
template <typename Type> struct RemoveReference<Type &&> {
    using Result = Type;
};

template <typename First, typename Second> constexpr bool kSame = false;
template <typename Type> constexpr bool kSame<Type, Type> = true;

/* Whether none of the types is there twice. */
template <typename First, typename... Rest> constexpr bool AreDistinct() {
    if constexpr (sizeof...(Rest) == 0) {
        return true;
    } else {
        return (!kSame<First, Rest> && ...) && AreDistinct<Rest...>();
    }
}

} // namespace detail

/* `Value` as something that may be moved from: std::move, which needs the C++ library. */
template <typename Type>
constexpr typename detail::RemoveReference<Type>::Result &&Move(Type &&Value) noexcept {
    return static_cast<typename detail::RemoveReference<Type>::Result &&>(Value);
}

/* The number of a value of an enumeration, for DbgPrint. */
template <typename Enumeration> constexpr ULONG Raw(Enumeration Value) {
    return static_cast<ULONG>(Value);
}

/* The base of what the kernel or a device has the address of: it can be neither copied nor moved. */
class Pinned {
public:
    Pinned(const Pinned &) = delete;
    Pinned &operator=(const Pinned &) = delete;

protected:
    Pinned() = default;
};

/* Selects the operator new of this header, which builds an object in given memory. */
struct InPlace {};

} // namespace xbox360

inline void *operator new(__SIZE_TYPE__, void *Address, xbox360::InPlace) noexcept {
    return Address;
}

namespace xbox360 {

/* A place for one object, which Create builds and Destroy ends. It is empty when it is zero. */
template <typename Type> class Place : Pinned {
public:
    bool IsEmpty() const { return !Present; }

    /* The object that is there now, also if it has constant members and another was there before. */
    Type &Get() { return *__builtin_launder(reinterpret_cast<Type *>(Memory)); }

    /* Not while there is an object. */
    template <typename... Arguments> void Create(Arguments &&...Values) {
        new (Memory, InPlace{}) Type{static_cast<Arguments &&>(Values)...};
        Present = true;
    }

    /* Not without an object. */
    void Destroy() {
        Present = false;
        Get().~Type();
    }

private:
    alignas(Type) unsigned char Memory[sizeof(Type)];
    bool Present;
};

/*
 * XBOX360_CALLBACK for a member function that is not static: XBOX360_CALLBACK_AS(
 * xbox360::MethodEntry<&Worker::Run>::Call, WorkerRun) defines the entry that calls Run of the
 * object that the console passes as the first argument, such as the context of a thread. A
 * routine that gets its context in another place, such as that of a DPC, needs a function of its
 * own.
 */
template <auto Method> struct MethodEntry;

namespace detail {

template <auto Method, typename Class, typename Result, typename... Arguments> struct MethodCall {
    static_assert(sizeof...(Arguments) <= 7, "a callback has at most 8 arguments");

    static Result Call(PVOID Object, Arguments... Values) {
        return (static_cast<Class *>(Object)->*Method)(static_cast<Arguments &&>(Values)...);
    }
};

} // namespace detail

template <typename Class, typename Result, typename... Arguments, bool NoThrow,
          Result (Class::*Method)(Arguments...) noexcept(NoThrow)>
struct MethodEntry<Method> : detail::MethodCall<Method, Class, Result, Arguments...> {};

template <typename Class, typename Result, typename... Arguments, bool NoThrow,
          Result (Class::*Method)(Arguments...) const noexcept(NoThrow)>
struct MethodEntry<Method> : detail::MethodCall<Method, const Class, Result, Arguments...> {};

/*
 * What a module does with a driver. The macro of the driver's kind, such as XBOX360_USB_DRIVER,
 * defines it: Prepare does everything that can fail, Discard takes that back, and Register gives
 * the driver to the kernel, which keeps it. A Register that can fail returns whether it did.
 */
template <typename Driver> struct Registration;

namespace detail {

/* Whether the registration can fail. */
template <typename Driver>
constexpr bool kCanRefuse = kSame<decltype(Registration<Driver>::Register()), bool>;

template <typename Driver> bool RegisterRefusable() {
    if constexpr (kCanRefuse<Driver>) {
        return Registration<Driver>::Register();
    } else {
        return true;
    }
}

template <typename Driver> void RegisterSure() {
    if constexpr (!kCanRefuse<Driver>) {
        Registration<Driver>::Register();
    }
}

} // namespace detail

/* Registers all of `Drivers`, or none and returns FALSE when one of them fails. */
template <typename... Drivers> BOOL LoadModule(HANDLE Module) {
    /* The kernel's list of drivers would not end if it got one twice. */
    static_assert(detail::AreDistinct<Drivers...>(), "a module lists a driver only once");
    /* After one that has worked, the module cannot be unloaded when the other fails. */
    static_assert((ULONG(detail::kCanRefuse<Drivers>) + ... + 0) <= 1,
                  "a module has only one driver whose registration can fail, such as a volume");
    ULONG Prepared = 0;
    ULONG Index = 0;

    if (((Registration<Drivers>::Prepare(Module) && ++Prepared != 0) && ...) &&
        (detail::RegisterRefusable<Drivers>() && ...)) {
        (detail::RegisterSure<Drivers>(), ...);
        return TRUE;
    }
    ((Index++ < Prepared ? Registration<Drivers>::Discard() : void()), ...);
    return FALSE;
}

} // namespace xbox360

/*
 * The entry point of a module with the given drivers. Nothing runs after the registration, so a
 * registered driver cannot be unloaded by a failure.
 */
#define XBOX360_MODULE(...)                                                                        \
    extern "C" BOOL DllMain(HANDLE Module, DWORD Reason, PVOID) {                                  \
        return Reason != DLL_PROCESS_ATTACH || ::xbox360::LoadModule<__VA_ARGS__>(Module);         \
    }                                                                                              \
    static_assert(true)

#endif
