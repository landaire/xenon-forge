//! Small messages from any thread to a device.

use core::cell::Cell;
use core::fmt;
use core::marker::PhantomData;
use core::marker::PhantomPinned;
use core::ptr::NonNull;

use super::block::Link;
use super::deferred::Deferred;
use super::device::Connection;
use super::driver::Driver;
use super::driver::DriverStatic;
use super::raw::DeferredRoutine;
use crate::spin_lock::SpinLock;

/// A driver that gets messages `M` from other threads, through a [`Mailbox`].
pub trait Receiver<M>: Driver {
    /// A message has come. It runs in the order of the other routines of the
    /// driver, some time after the post. Not called after the removal of the
    /// device.
    fn received(&mut self, device: &mut Connection<'_, Self>, message: M);
}

/// Up to `N` messages `M` that wait for a device of the driver `D`.
/// [`usb::mailbox!`](super::mailbox!) defines one as a static.
///
/// The static is the address for every thread. The device that opens it gets
/// what is posted, until it drops its [`OpenMailbox`] or is removed.
///
/// It is for commands of some bytes, now and then: each is copied into the
/// mailbox and out of it. For data that goes to the device, see
/// [`Outlet`](super::Outlet).
pub struct Mailbox<D, M, const N: usize> {
    deferred: Deferred,
    queue: SpinLock<Queue<M, N>>,
    /// The device that has it open. Only the routines of the driver use it.
    link: Cell<Option<NonNull<Link>>>,

    _driver: PhantomData<fn() -> D>,
    _pinned: PhantomPinned,
}

// SAFETY: the queue has a lock, and messages may go to another thread. Only
// the routines of the driver use the rest, which run on one hardware thread,
// one at a time.
unsafe impl<D, M, const N: usize> Sync for Mailbox<D, M, N> where M: Send {}

struct Queue<M, const N: usize> {
    is_open: bool,
    messages: [Option<M>; N],
    first: usize,
    count: usize,
}

impl<M, const N: usize> Queue<M, N> {
    fn push(&mut self, message: M) -> Result<(), M> {
        if self.count == N {
            return Err(message);
        }

        self.messages[(self.first + self.count) % N] = Some(message);
        self.count += 1;

        Ok(())
    }

    fn pop(&mut self) -> Option<M> {
        if self.count == 0 {
            return None;
        }

        let message = self.messages[self.first].take();
        self.first = (self.first + 1) % N;
        self.count -= 1;

        message
    }
}

impl<D, M, const N: usize> Mailbox<D, M, N>
where
    D: Receiver<M> + DriverStatic,
    M: Send + 'static,
{
    /// For [`usb::mailbox!`](super::mailbox!).
    ///
    /// # Safety
    ///
    /// The mailbox is a static, and `routine` runs its [`run`](Self::run).
    #[doc(hidden)]
    pub const unsafe fn new(routine: DeferredRoutine) -> Self {
        const { assert!(N != 0, "a mailbox has room for a message") };

        Self {
            deferred: Deferred::new(routine),
            queue: SpinLock::new(Queue {
                is_open: false,
                messages: [const { None }; N],
                first: 0,
                count: 0,
            }),
            link: Cell::new(None),

            _driver: PhantomData,
            _pinned: PhantomPinned,
        }
    }

    /// Gives the message to the device, for [`Receiver::received`]. It never
    /// waits, and can be called on every hardware thread, up to
    /// `DISPATCH_LEVEL`.
    ///
    /// `Ok` means that the message waits for the device. When that is unplugged
    /// before, the message is dropped.
    pub fn post(&'static self, message: M) -> Result<(), PostError<M>> {
        let mut queue = self.queue.lock();
        if !queue.is_open {
            return Err(PostError::Closed(message));
        }
        queue.push(message).map_err(PostError::Full)?;

        // With the lock, so none comes after the close.
        self.deferred.request();

        Ok(())
    }

    /// `None` when a device has it open.
    pub(super) fn open(&'static self, link: NonNull<Link>) -> Option<OpenMailbox<D, M, N>> {
        if self.link.get().is_some() {
            return None;
        }

        // SAFETY: the link is part of the static of the driver.
        let mailboxes = unsafe { &(*link.as_ptr()).mailboxes };
        mailboxes.set(mailboxes.get() + 1);

        self.deferred.prepare();
        self.link.set(Some(link));
        self.queue.lock().is_open = true;

        Some(OpenMailbox {
            mailbox: self,
            _thread: PhantomData,
        })
    }

    /// The deferred routine.
    ///
    /// # Safety
    ///
    /// The kernel calls, on the hardware thread of the other routines of the
    /// driver.
    #[doc(hidden)]
    pub unsafe fn run(&'static self) {
        // As many can wait now. What comes during these has asked for another
        // call, before which the other drivers have their turn.
        for _ in 0..N {
            let message = self.queue.lock().pop();
            let (Some(message), Some(link)) = (message, self.link.get()) else {
                return;
            };

            // SAFETY: by the caller, and there is no reference to the driver
            // or a device here. The device of the link has the mailbox open.
            let is_served = unsafe {
                D::with_device(link.as_ptr(), |driver, device| {
                    driver.received(device, message);
                })
            };
            if !is_served {
                // The device was removed. A driver can have kept the handle.
                self.queue.lock().is_open = false;
            }
        }
    }

    fn close(&'static self) {
        self.queue.lock().is_open = false;
        if let Some(link) = self.link.take() {
            // SAFETY: as in `open`.
            let mailboxes = unsafe { &(*link.as_ptr()).mailboxes };
            mailboxes.set(mailboxes.get() - 1);
        }

        // The drop of a message is code of the driver, so it has no lock.
        while let Some(message) = { self.queue.lock().pop() } {
            drop(message);
        }
    }
}

impl<D, M, const N: usize> fmt::Debug for Mailbox<D, M, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mailbox").finish_non_exhaustive()
    }
}

/// A [`Mailbox`] that a device has open. Dropping it closes the mailbox, and
/// drops the messages that wait. The next device begins with an empty one.
pub struct OpenMailbox<D, M, const N: usize>
where
    D: Receiver<M> + DriverStatic,
    M: Send + 'static,
{
    mailbox: &'static Mailbox<D, M, N>,

    /// Only the routines of the driver close it.
    _thread: PhantomData<*mut ()>,
}

impl<D, M, const N: usize> Drop for OpenMailbox<D, M, N>
where
    D: Receiver<M> + DriverStatic,
    M: Send + 'static,
{
    fn drop(&mut self) {
        self.mailbox.close();
    }
}

impl<D, M, const N: usize> fmt::Debug for OpenMailbox<D, M, N>
where
    D: Receiver<M> + DriverStatic,
    M: Send + 'static,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenMailbox").finish_non_exhaustive()
    }
}

/// Why a message was not taken. It has the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostError<M> {
    /// No device has the mailbox open.
    Closed(M),
    /// As many messages wait as there is room for.
    Full(M),
}

impl<M> PostError<M> {
    pub fn into_message(self) -> M {
        match self {
            Self::Closed(message) | Self::Full(message) => message,
        }
    }
}

impl<M> fmt::Display for PostError<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Closed(_) => "no device has the mailbox open",
            Self::Full(_) => "the mailbox is full",
        })
    }
}

impl<M> core::error::Error for PostError<M> where M: fmt::Debug {}

/// Defines a [`Mailbox`] as a static. Import it as `usb::mailbox!`:
///
/// ```text
/// usb::mailbox! {
///     static REMOTE: Mailbox<HidLog, Command, 8>;
/// }
/// ```
#[macro_export]
macro_rules! usb_mailbox {
    ($(#[$attribute:meta])* $vis:vis static $name:ident: Mailbox<$driver:ty, $message:ty, $room:tt>;) => {
        $(#[$attribute])*
        $vis static $name: $crate::usb::Mailbox<$driver, $message, { $room }> = {
            unsafe extern "C" fn run(
                _call: ::core::ptr::NonNull<$crate::sys::xboxkrnl::Kdpc>,
                _context: *mut ::core::ffi::c_void,
                _argument1: u32,
                _argument2: u32,
            ) {
                // SAFETY: only the kernel has this routine.
                unsafe { $name.run() }
            }

            // SAFETY: this is the static, and the routine is that of it.
            unsafe {
                $crate::usb::Mailbox::new($crate::__entry!($crate::usb::raw::DeferredRoutine, run))
            }
        };
    };
}
