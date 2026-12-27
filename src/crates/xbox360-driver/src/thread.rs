//! Threads of a module.

use core::ffi::c_void;
use core::time::Duration;

use xbox360_sys::xboxkrnl::Handle;
use xbox360_sys::xboxkrnl::ThreadCreationFlags;

use crate::Failure;
use crate::debug_print;
use crate::kernel;
use crate::module::Prepared;

/// Work that a module does on a thread of its own. [`thread!`](crate::thread!)
/// defines what the kernel needs, and [`module!`](crate::module!) starts it.
///
/// ```text
/// impl Thread for Printer {
///     fn run() { .. }
/// }
/// xbox360_driver::thread!(Printer);
/// xbox360_driver::module!(NetLog, Printer);
/// ```
///
/// The thread starts once nothing can unload the module any more: after the
/// registration that can fail. Nothing ends it but its own return, because a
/// registered module stays until the console is turned off.
pub trait Thread: 'static {
    const CLASS: ThreadClass = ThreadClass::Normal;

    /// Runs on the thread, at `PASSIVE_LEVEL`. It has no `self`: what it
    /// shares with the drivers is in statics, such as a
    /// [`SpinLock`](crate::SpinLock).
    fn run();
}

/// When the kernel lets a [`Thread`] run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThreadClass {
    /// In the time that the kernel keeps for the system, on hardware threads
    /// 2 to 5. It takes nothing from the title. In a module that loads before
    /// the USB controllers start, it can begin much later.
    Normal,
    /// At once, and before the normal threads of a title. For a thread that
    /// waits nearly all the time, or works only for a moment.
    High,
}

/// A thread, for code that several threads run and that keeps something for
/// each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ThreadId(usize);

impl ThreadId {
    /// The thread that runs. A deferred call has that of the thread that it
    /// interrupts.
    pub fn current() -> Self {
        #[cfg(any(target_os = "xbox360", xbox360_docs))]
        let thread = xbox360_sys::processor::current_thread() as usize;
        #[cfg(not(any(target_os = "xbox360", xbox360_docs)))]
        let thread = {
            std::thread_local!(static PLACE: u8 = const { 0 });
            PLACE.with(|place| core::ptr::from_ref(place).addr())
        };

        Self(thread)
    }
}

/// Lets the thread sleep for at least `duration`, as a [`Thread`] does between
/// two looks at what a driver has left for it. Like [`Lock`](crate::Lock), it
/// is only for code below `DISPATCH_LEVEL`.
#[cfg(any(target_os = "xbox360", xbox360_docs))]
pub fn sleep(duration: Duration) {
    use xbox360_sys::xboxkrnl::KeDelayExecutionThread;
    use xbox360_sys::xboxkrnl::ProcessorMode;

    // Below 0 for a time from now on.
    let interval = -kernel::time_units(duration);

    // SAFETY: the interval is valid for the call.
    unsafe { KeDelayExecutionThread(ProcessorMode::Kernel, false, &interval) };
}

/// As on the console.
#[cfg(not(any(target_os = "xbox360", xbox360_docs)))]
pub fn sleep(duration: Duration) {
    std::thread::sleep(duration);
}

/// `KSTART_ROUTINE`.
#[doc(hidden)]
pub type StartRoutine = unsafe extern "C" fn(*mut c_void);

/// A thread that only has to be started.
#[doc(hidden)]
pub struct PreparedThread {
    start: StartRoutine,
    class: ThreadClass,
}

impl PreparedThread {
    /// # Safety
    ///
    /// Any thread can run `start`, once.
    pub unsafe fn new(start: StartRoutine, class: ThreadClass) -> Self {
        Self { start, class }
    }
}

impl Prepared for PreparedThread {
    fn register(self) {
        let flags = match self.class {
            ThreadClass::Normal => ThreadCreationFlags::SYSTEM_PROCESS,
            ThreadClass::High => {
                ThreadCreationFlags::SYSTEM_PROCESS | ThreadCreationFlags::PRIORITY_CLASS_13
            }
        };
        let mut thread = Handle::NULL;

        // SAFETY: by the caller of `new`. The module stays loaded from here
        // on, and with it the routine.
        let status = unsafe {
            kernel::ExCreateThread(
                &mut thread,
                0,
                core::ptr::null_mut(),
                None,
                self.start,
                core::ptr::null_mut(),
                flags,
            )
        };
        if let Err(failure) = Failure::check(status) {
            // The drivers are registered, so the module cannot leave.
            debug_print!("a thread of a module did not start, status %08X\n", failure);
            return;
        }

        // SAFETY: the handle is this function's. The thread runs without one.
        unsafe { kernel::NtClose(thread) };
    }

    fn discard(self) {}
}

/// Defines the entry of a [`Thread`] for the kernel.
#[macro_export]
macro_rules! thread {
    ($thread:ty) => {
        const _: () = {
            unsafe extern "C" fn run(_context: *mut ::core::ffi::c_void) {
                <$thread as $crate::Thread>::run();
            }

            // SAFETY: there is nothing to prepare that has a contract.
            unsafe impl $crate::module::Component for $thread {
                type Prepared = $crate::thread::PreparedThread;

                unsafe fn prepare(
                    _module: $crate::module::Module,
                ) -> Result<Self::Prepared, $crate::Failure> {
                    // SAFETY: the routine only calls a safe function.
                    Ok(unsafe {
                        $crate::thread::PreparedThread::new(
                            $crate::__entry!($crate::thread::StartRoutine, run),
                            <$thread as $crate::Thread>::CLASS,
                        )
                    })
                }
            }
        };
    };
}
