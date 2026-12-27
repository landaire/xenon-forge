use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::Deref;
use core::ops::DerefMut;

use xbox360_sys::xboxkrnl::Irql;
use xbox360_sys::xboxkrnl::KspinLock;

use crate::kernel;

/// A value for all hardware threads, also at `DISPATCH_LEVEL`. The others spin
/// until the owner is done, so it does no more than a copy with it.
pub(crate) struct SpinLock<T> {
    lock: KspinLock,
    value: UnsafeCell<T>,
}

// SAFETY: every access to the value has the lock.
unsafe impl<T> Sync for SpinLock<T> where T: Send {}

impl<T> SpinLock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            lock: KspinLock::new(),
            value: UnsafeCell::new(value),
        }
    }

    pub fn lock(&self) -> SpinLocked<'_, T> {
        // SAFETY: the lock is that of this value. `SpinLocked` releases it with
        // the level that it returns.
        let level = unsafe { kernel::KfAcquireSpinLock(self.lock.as_ptr()) };

        SpinLocked {
            lock: self,
            level,
            _thread: PhantomData,
        }
    }
}

/// The value of a [`SpinLock`] while a thread has it.
pub(crate) struct SpinLocked<'a, T> {
    lock: &'a SpinLock<T>,
    /// That of the thread before.
    level: Irql,

    /// The thread that locked has to unlock.
    _thread: PhantomData<*mut ()>,
}

impl<T> Deref for SpinLocked<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this has the lock.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for SpinLocked<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as above, and it is borrowed exclusively.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for SpinLocked<'_, T> {
    fn drop(&mut self) {
        // SAFETY: this thread has the lock since it had this level.
        unsafe { kernel::KfReleaseSpinLock(self.lock.lock.as_ptr(), self.level) };
    }
}
