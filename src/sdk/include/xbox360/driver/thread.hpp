/*
 * Threads of a module in C++.
 *
 *     class Printer {
 *     public:
 *         static void Run();
 *     };
 *     XBOX360_THREAD(Printer);
 *     XBOX360_MODULE(NetLog, Printer);
 *
 * The thread starts once nothing can unload the module any more: after the
 * registration that can fail. Nothing ends it but its own return, because a
 * registered module stays until the console is turned off.
 *
 * Run is at PASSIVE_LEVEL. What the thread shares with the drivers is in
 * statics, such as a SpinLock.
 */

#ifndef XBOX360_DRIVER_THREAD_HPP
#define XBOX360_DRIVER_THREAD_HPP

#include <xbox360/driver/module.hpp>

namespace xbox360 {

/* When the kernel lets a thread run. A class has the member kClass for another one than Normal. */
enum class ThreadClass : ULONG {
    /*
     * In the time that the kernel keeps for the system, on hardware threads 2 to 5. It takes
     * nothing from the title. In a module that loads before the USB controllers start, it can begin
     * much later.
     */
    Normal = 0,
    /*
     * At once, and before the normal threads of a title. For a thread that waits nearly all the
     * time, or works only for a moment.
     */
    High = EX_CREATE_FLAG_PRIORITY_CLASS_HIGH,
};

namespace detail {

/* Class::kClass if there is one. */
template <typename Class> constexpr decltype(ThreadClass(Class::kClass)) ClassOf(int) {
    return Class::kClass;
}
template <typename Class> constexpr ThreadClass ClassOf(...) {
    return ThreadClass::Normal;
}

template <typename Class> struct ModuleThread {
    static constexpr ThreadClass kClass = ClassOf<Class>(0);

    static VOID Run(PVOID) { Class::Run(); }
};

XBOX360_DRIVER_CODE inline void StartThread(PKSTART_ROUTINE Routine, ThreadClass Class) {
    HANDLE Thread;
    NTSTATUS Status = ExCreateThread(&Thread, 0, nullptr, nullptr, Routine, nullptr,
                                     EX_CREATE_FLAG_SYSTEM | static_cast<ULONG>(Class));

    if (!NT_SUCCESS(Status)) {
        /* The drivers are registered, so the module cannot leave. */
        DbgPrint("a thread of a module did not start, status %08lX\n", Status);
        return;
    }
    /* The thread runs without it. */
    NtClose(Thread);
}

} // namespace detail

} // namespace xbox360

/* Gives the module the thread of the class. `Thread` is its plain name. XBOX360_MODULE lists it. */
#define XBOX360_THREAD(Thread)                                                                     \
    XBOX360_CALLBACK_AS(::xbox360::detail::ModuleThread<Thread>::Run, Thread##_run);               \
    template <> struct xbox360::Registration<Thread> {                                             \
        static bool Prepare(HANDLE) { return true; }                                               \
        static void Discard() {}                                                                   \
        static void Register() {                                                                   \
            using Entry = ::xbox360::detail::ModuleThread<Thread>;                                 \
                                                                                                   \
            ::xbox360::detail::StartThread(XBOX360_CALLBACK_AS_OF(Entry::Run, Thread##_run),       \
                                           Entry::kClass);                                         \
        }                                                                                          \
    }

#endif
