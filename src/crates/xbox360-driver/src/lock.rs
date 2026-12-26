use core::cell::Cell;
use core::cell::UnsafeCell;
use core::fmt;
use core::marker::PhantomData;
use core::ops::Deref;
use core::ops::DerefMut;

use xbox360_sys::xboxkrnl::RtlCriticalSection;

use crate::Failure;
use crate::kernel;
use crate::pool::PoolBox;

/// A value that one thread at a time may use, for the routines that several
/// threads run at once.
///
/// [`enter`](Self::enter) waits, so a lock is only for code below
/// `DISPATCH_LEVEL`. The routines of a [`usb`](crate::usb) driver run at that
/// level and cannot use one.
///
/// ```compile_fail,E0499
/// # use xbox360_driver::Lock;
/// fn exchange(first: &mut Vec<u8>, second: &mut Vec<u8>) {}
///
/// fn twice(shared: &Lock<Vec<u8>>) {
///     let mut entered = shared.enter();
///     exchange(&mut entered, &mut entered);
/// }
/// ```
///
/// What is taken out of the value does not stay behind the lock:
///
/// ```compile_fail,E0597
/// # use xbox360_driver::Lock;
/// fn keep<'a>(shared: &'a Lock<Vec<u8>>, kept: &mut &'a [u8]) {
///     let entered = shared.enter();
///     *kept = &entered;
/// }
/// ```
///
/// ```compile_fail,E0277
/// # use xbox360_driver::Lock;
/// fn send(shared: &'static Lock<Vec<u8>>) {
///     let entered = shared.enter();
///     std::thread::spawn(move || drop(entered));
/// }
/// ```
pub struct Lock<T> {
    /// In the pool, because the kernel's critical section holds addresses of
    /// itself, so it cannot be moved.
    block: PoolBox<Block<T>>,
}

struct Block<T> {
    section: RtlCriticalSection,
    /// Whether there is a [`Locked`]. Only the thread with the lock uses it.
    is_entered: Cell<bool>,
    value: UnsafeCell<T>,
}

// SAFETY: the value can be sent, and a critical section belongs to no thread
// while nobody is in it.
unsafe impl<T> Send for Lock<T> where T: Send {}
// SAFETY: the critical section lets one thread at a time to the value and to
// the mark.
unsafe impl<T> Sync for Lock<T> where T: Send {}

impl<T> Lock<T> {
    /// `INSUFFICIENT_RESOURCES` when there is no memory left.
    pub fn new(value: T) -> Result<Self, Failure> {
        let block = PoolBox::new(Block {
            section: RtlCriticalSection::new(),
            is_entered: Cell::new(false),
            value: UnsafeCell::new(value),
        })?;

        // SAFETY: the section is at its place, and nobody else knows it.
        unsafe { kernel::RtlInitializeCriticalSection(block.section.as_ptr()) };

        Ok(Self { block })
    }

    /// Waits for the other threads.
    ///
    /// # Panics
    ///
    /// When this thread already is in the lock. It would have the value twice.
    pub fn enter(&self) -> Locked<'_, T> {
        let block = &*self.block;

        // SAFETY: the section is initialized. The critical region keeps the
        // thread from being suspended or ended while it has the lock.
        unsafe {
            kernel::KeEnterCriticalRegion();
            kernel::RtlEnterCriticalSection(block.section.as_ptr());
        }
        if block.is_entered.replace(true) {
            entered_twice(block);
        }

        Locked {
            block,
            _thread: PhantomData,
        }
    }
}

impl<T> fmt::Debug for Lock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lock").finish_non_exhaustive()
    }
}

/// The value of a [`Lock`]. Its drop lets the next thread in.
pub struct Locked<'a, T> {
    block: &'a Block<T>,

    /// The thread that entered has to leave.
    _thread: PhantomData<*mut ()>,
}

// SAFETY: a shared guard gives only shared references to the value.
unsafe impl<T> Sync for Locked<'_, T> where T: Sync {}

impl<T> Deref for Locked<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this thread is in the lock, once.
        unsafe { &*self.block.value.get() }
    }
}

impl<T> DerefMut for Locked<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as above, and the guard is borrowed exclusively.
        unsafe { &mut *self.block.value.get() }
    }
}

impl<T> Drop for Locked<'_, T> {
    fn drop(&mut self) {
        self.block.is_entered.set(false);
        leave(self.block);
    }
}

fn leave<T>(block: &Block<T>) {
    // SAFETY: this thread has entered the section and the region.
    unsafe {
        kernel::RtlLeaveCriticalSection(block.section.as_ptr());
        kernel::KeLeaveCriticalRegion();
    }
}

#[cold]
fn entered_twice<T>(block: &Block<T>) -> ! {
    // The first guard is still there.
    leave(block);

    panic!("a thread enters a lock twice");
}
