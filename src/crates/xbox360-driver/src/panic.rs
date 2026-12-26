use core::panic::PanicInfo;
use core::sync::atomic::AtomicU32;
use core::sync::atomic::Ordering;

use xbox360_sys::processor;
use xbox360_sys::xboxkrnl::BugCheckCode;
use xbox360_sys::xboxkrnl::Irql;
use xbox360_sys::xboxkrnl::KeBugCheckEx;
use xbox360_sys::xboxkrnl::KeDelayExecutionThread;
use xbox360_sys::xboxkrnl::ProcessorMode;

/// The thread that loads the module, 0 when it is loaded.
static LOADER: AtomicU32 = AtomicU32::new(0);

pub(crate) fn set_loading(loading: bool) {
    let thread = if loading {
        processor::current_thread()
    } else {
        0
    };

    LOADER.store(thread, Ordering::Relaxed);
}

/// What the panic handler of a driver should do:
///
/// ```ignore
/// #[panic_handler]
/// fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
///     xbox360_driver::panic(info)
/// }
/// ```
///
/// It prints the place and the message, if that is a constant. Where the
/// kernel has called the module, or the thread has a [`Lock`](crate::Lock),
/// somebody waits for what cannot come any more, such as a title for its read.
/// So the console stops with a bug check and restarts, and the module host
/// knows which module stopped. That is so
///
/// - at `DISPATCH_LEVEL`, where the routines of a USB driver run;
/// - in a critical region, in which the kernel sends requests to a file
///   system, and in which a lock is held;
/// - in the thread that loads the module, which has the loader's lock.
///
/// Any other thread is one of the module. Only that thread stops.
pub fn panic(info: &PanicInfo<'_>) -> ! {
    const STATUS_ASSERTION_FAILURE: u32 = 0xc000_0420;
    const HOUR: i64 = -10_000_000 * 3600;

    let (file, line) = match info.location() {
        Some(location) => (location.file(), location.line()),
        None => ("", 0),
    };
    let message = info.message().as_str().unwrap_or("");

    // SAFETY: each `%.*s` takes the length and the address of a text.
    unsafe {
        xbox360_sys::xboxkrnl::DbgPrint(
            c"panic at %.*s:%u: %.*s\n".as_ptr().cast(),
            file.len() as u32,
            file.as_ptr(),
            line,
            message.len() as u32,
            message.as_ptr(),
        );
    }

    let loads = LOADER.load(Ordering::Relaxed) == processor::current_thread();
    if loads || processor::current_irql() >= Irql::DISPATCH || is_in_critical_region() {
        // The form of an exception that nobody handled, with an address in
        // this module as its place.
        KeBugCheckEx(
            BugCheckCode::KMODE_EXCEPTION_NOT_HANDLED,
            STATUS_ASSERTION_FAILURE,
            panic as *const () as usize as u32,
            line,
            0,
        );
    }

    loop {
        // SAFETY: the interval is a live constant, and the thread may wait.
        unsafe { KeDelayExecutionThread(ProcessorMode::Kernel, false, &HOUR) };
    }
}

fn is_in_critical_region() -> bool {
    /// `KernelApcDisable` of the kernel's `KTHREAD`, which is 0 outside.
    const KERNEL_APC_DISABLE: usize = 0xb0;

    let count = processor::current_thread() as usize + KERNEL_APC_DISABLE;

    // SAFETY: the object of the thread that runs is valid, and only that
    // thread writes the field.
    unsafe { (count as *const u32).read() != 0 }
}
