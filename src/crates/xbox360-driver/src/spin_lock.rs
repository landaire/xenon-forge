use core::cell::UnsafeCell;
use core::fmt;
use core::marker::PhantomData;
use core::ops::Deref;
use core::ops::DerefMut;

use xbox360_sys::xboxkrnl::Irql;
use xbox360_sys::xboxkrnl::KspinLock;

use crate::kernel;

/// A value for all hardware threads, also at `DISPATCH_LEVEL`, where a
/// [`Lock`](crate::Lock) cannot be used. The others spin until the owner is
/// done, so it does no more than a copy with it.
///
/// ```
/// # use xbox360_driver::SpinLock;
/// static SEEN: SpinLock<[u32; 4]> = SpinLock::new([0; 4]);
///
/// fn count(kind: usize) {
///     SEEN.with(|seen| seen[kind] += 1);
/// }
/// ```
///
/// The value does not leave the lock:
///
/// ```compile_fail
/// # use xbox360_driver::SpinLock;
/// fn keep<'a>(shared: &'a SpinLock<Vec<u8>>) -> &'a mut Vec<u8> {
///     shared.with(|value| value)
/// }
/// ```
pub struct SpinLock<T> {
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

    /// Runs `work` with the value, at `DISPATCH_LEVEL`. So `work` must not
    /// wait, and the same lock in it is never free.
    pub fn with<R>(&self, work: impl FnOnce(&mut T) -> R) -> R {
        work(&mut self.lock())
    }

    pub(crate) fn lock(&self) -> SpinLocked<'_, T> {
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

impl<T> fmt::Debug for SpinLock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SpinLock").finish_non_exhaustive()
    }
}

/// The value of a [`SpinLock`] while a thread has it. Only this crate gets
/// one: guards that end in another order than they began would leave a thread
/// at the wrong level.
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
