//! A call that any hardware thread asks for, and that the kernel makes in the
//! order of the routines of USB drivers.

use core::cell::Cell;

use xbox360_sys::processor::HardwareThread;
use xbox360_sys::xboxkrnl::Kdpc;

use super::raw::DeferredRoutine;
use crate::kernel;

/// On which the kernel runs all routines of USB drivers.
pub(super) const USB_THREAD: HardwareThread = HardwareThread::new(2).expect("one of six");

/// It is part of a static, because the kernel has its address while it is
/// asked for.
pub(super) struct Deferred {
    call: Kdpc,
    routine: DeferredRoutine,
    is_prepared: Cell<bool>,
}

impl Deferred {
    pub const fn new(routine: DeferredRoutine) -> Self {
        Self {
            call: Kdpc::new(),
            routine,
            is_prepared: Cell::new(false),
        }
    }

    /// Before the first [`request`](Self::request), in a routine of the driver.
    pub fn prepare(&self) {
        // Once: the kernel can still have it from the last device.
        if self.is_prepared.replace(true) {
            return;
        }

        // SAFETY: nobody has asked for the call yet, so only this thread uses
        // it.
        unsafe {
            kernel::KeInitializeDpc(self.call.as_ptr(), self.routine, core::ptr::null_mut());
            self.call.set_target_processor(Some(USB_THREAD));
        }
    }

    /// Asks for one call after this. Nothing changes when one is asked for
    /// that has not begun.
    pub fn request(&'static self) {
        // SAFETY: the call was prepared before anybody could get here, and
        // stays in place for ever.
        unsafe { kernel::KeInsertQueueDpc(self.call.as_ptr(), 0, 0) };
    }
}
