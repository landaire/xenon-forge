//! Timers of a device.
//!
//! The kernel can call the routine of a timer that was stopped: it takes all
//! timers that are due off its list, and then calls their routines one after
//! the other. The first can stop the second, or drop its device. So a timer
//! lies in the static of its driver, where nothing frees it, and remembers
//! from when on it was meant to expire.

use core::cell::Cell;
use core::fmt;
use core::marker::PhantomData;
use core::marker::PhantomPinned;
use core::pin::Pin;
use core::ptr::NonNull;
use core::time::Duration;

use xbox360_sys::processor::HardwareThread;
use xbox360_sys::xboxkrnl::Kdpc;
use xbox360_sys::xboxkrnl::Ktimer;
use xbox360_sys::xboxkrnl::ProcessType;
use xbox360_sys::xboxkrnl::TimerType;

use super::block::Link;
use super::driver::Driver;
use super::pinned;
use super::raw::DeferredRoutine;
use crate::kernel;

/// On which the kernel runs all routines of USB drivers.
const USB_THREAD: HardwareThread = HardwareThread::new(2).expect("one of six");

/// The kernel's timer and the deferred call that it makes.
#[repr(C)]
pub struct TimerBlock {
    /// First: the kernel gives its address to the routine.
    call: Kdpc,
    timer: Ktimer,
    link: Cell<*const Link>,
    id: Cell<TimerId>,
    /// The time from which on it may expire. `None` while it is stopped.
    due: Cell<Option<u64>>,
    /// A [`Timer`] has the block.
    held: Cell<bool>,
    _pinned: PhantomPinned,
}

impl TimerBlock {
    pub(super) const fn new() -> Self {
        Self {
            call: Kdpc::new(),
            timer: Ktimer::new(),
            link: Cell::new(core::ptr::null()),
            id: Cell::new(TimerId(0)),
            due: Cell::new(None),
            held: Cell::new(false),
            _pinned: PhantomPinned,
        }
    }

    /// `link` is valid for the life of the block.
    pub(super) fn prepare(&self, link: NonNull<Link>, index: usize, routine: DeferredRoutine) {
        self.link.set(link.as_ptr());
        self.id.set(TimerId(index));

        // SAFETY: nothing else refers to the objects before the registration,
        // and they stay in place for ever.
        unsafe {
            kernel::KeInitializeDpc(self.call.as_ptr(), routine, core::ptr::null_mut());
            self.call.set_target_processor(Some(USB_THREAD));
            kernel::KeInitializeTimerEx(
                self.timer.as_ptr(),
                TimerType::Notification,
                ProcessType::SYSTEM,
            );
        }
    }

    /// The block of a call that the kernel makes.
    ///
    /// # Safety
    ///
    /// The call is that of a [`TimerBlock`] in a static, and the pointer comes
    /// from [`TimerBlock::start`].
    pub(super) unsafe fn from_call(call: NonNull<Kdpc>) -> Pin<&'static Self> {
        // SAFETY: by the caller; the call is the first field of a block.
        unsafe { pinned::from_address(call.as_ptr()) }
    }

    pub(super) fn link(&self) -> *const Link {
        self.link.get()
    }

    pub(super) fn id(&self) -> TimerId {
        self.id.get()
    }

    pub(super) fn is_free(&self) -> bool {
        !self.held.get()
    }

    /// Marks the free block as owned.
    pub(super) fn take(&self) {
        self.held.set(true);
    }

    fn start(self: Pin<&'static Self>, after: Duration) {
        // The kernel takes a negative time as one from now on, and 0 as one
        // that has passed.
        let after = units(after).max(1);

        // SAFETY: the objects are initialized and stay in place for ever. The
        // time is read first, so the kernel's is not before this one.
        unsafe {
            self.due.set(Some(
                kernel::KeQueryInterruptTime().saturating_add_signed(after),
            ));
            kernel::KeSetTimerEx(
                self.timer.as_ptr(),
                -after,
                0,
                pinned::address::<_, Kdpc>(self).as_ptr(),
            );
        }
    }

    fn stop(&self) {
        // Most timers have expired when their device goes.
        if self.due.take().is_some() {
            // SAFETY: the timer is initialized.
            unsafe { kernel::KeCancelTimer(self.timer.as_ptr()) };
        }
    }

    /// Whether the kernel's call is the one that was asked for. It is not when
    /// the timer was stopped, or started anew, after the kernel had decided to
    /// call.
    pub(super) fn has_expired(&self) -> bool {
        // SAFETY: the function has no conditions.
        let now = unsafe { kernel::KeQueryInterruptTime() };
        let has_expired = self.due.get().is_some_and(|due| due <= now);
        if has_expired {
            self.due.set(None);
        }

        has_expired
    }
}

/// In the kernel's units of 100 ns, up to the most that it can count.
const fn units(time: Duration) -> i64 {
    const PER_SECOND: u64 = 10_000_000;

    // Without `as_nanos`, whose 128 bits need a large division.
    let units = time
        .as_secs()
        .saturating_mul(PER_SECOND)
        .saturating_add(time.subsec_nanos() as u64 / 100);

    if units > i64::MAX as u64 {
        i64::MAX
    } else {
        units as i64
    }
}

/// A timer of a device of the driver `D`.
///
/// It expires once for each start, with a call of [`Driver::expired`]. One
/// that is to repeat is started again there. Dropping it stops it. After that,
/// and after the removal of its device, no call comes.
pub struct Timer<D: Driver> {
    block: Pin<&'static TimerBlock>,
    _driver: PhantomData<fn() -> D>,
}

impl<D> Timer<D>
where
    D: Driver,
{
    /// Makes the handle of a block of the driver that was taken for it.
    pub(super) fn new(block: Pin<&'static TimerBlock>) -> Self {
        Self {
            block,
            _driver: PhantomData,
        }
    }

    /// Lets the timer expire once, `after` this time or up to some
    /// milliseconds later. If it runs already, only the new time counts.
    pub fn start(&self, after: Duration) {
        self.block.start(after);
    }

    pub fn stop(&self) {
        self.block.stop();
    }

    /// Whether [`Driver::expired`] will still be called.
    pub fn is_running(&self) -> bool {
        self.block.due.get().is_some()
    }

    /// Tells the timers of a device apart.
    pub fn id(&self) -> TimerId {
        self.block.id()
    }
}

impl<D> Drop for Timer<D>
where
    D: Driver,
{
    fn drop(&mut self) {
        self.block.stop();
        self.block.held.set(false);
    }
}

impl<D> fmt::Debug for Timer<D>
where
    D: Driver,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Timer")
            .field("id", &self.id())
            .field("is_running", &self.is_running())
            .finish()
    }
}

/// Which [`Timer`] of a device has expired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimerId(usize);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_in_units_of_the_kernel() {
        assert_eq!(units(Duration::ZERO), 0);
        assert_eq!(units(Duration::from_nanos(199)), 1);
        assert_eq!(units(Duration::from_millis(1500)), 15_000_000);
        assert_eq!(units(Duration::MAX), i64::MAX);
    }
}
