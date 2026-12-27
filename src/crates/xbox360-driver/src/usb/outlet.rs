//! Data from any thread to an endpoint, such as the frames of a network.
//!
//! The queue consists of the transfers themselves: a sender copies its data
//! into the buffer that the controller reads, and nothing copies it again.
//! A sender uses only the buffers and what the lock guards. The blocks of the
//! transfers belong to the routines of the driver, as everywhere.

use core::cell::Cell;
use core::fmt;
use core::marker::PhantomData;
use core::marker::PhantomPinned;
use core::pin::Pin;
use core::ptr::NonNull;

use xbox360_sys::status::NtStatus;

use super::block::Link;
use super::block::Run;
use super::block::TransferBlock;
use super::code::Out;
use super::code::PacketSize;
use super::deferred::Deferred;
use super::device::Connection;
use super::driver::Driver;
use super::driver::DriverStatic;
use super::handle::Endpoint;
use super::handle::Output;
use super::handle::TooLong;
use super::raw::AsyncTransfer;
use super::raw::DeferredRoutine;
use super::raw::TransferCompleted;
use crate::Failure;
use crate::pinned;
use crate::spin_lock::SpinLock;

/// A driver that lets other threads send to a device, through an [`Outlet`].
pub trait Sender: Driver {
    /// The device did not take what a thread has sent. The endpoint sends no
    /// more until its [`Endpoint::reset`] ([`OpenOutlet::output`]). Not called
    /// after the removal of the device.
    fn send_failed(&mut self, device: &mut Connection<'_, Self>, failure: Failure);
}

/// `N` transfers of a device of the driver `D` that every thread can send.
/// [`usb::outlet!`](super::outlet!) defines one as a static.
///
/// The static is the address for every thread. The device that opens it sends
/// what they give it, in the order in which they gave it, until it drops its
/// [`OpenOutlet`] or is removed.
pub struct Outlet<D, const N: usize> {
    deferred: Deferred,
    queue: SpinLock<Queue<N>>,

    /// The device that has it open. This and the rest are only for the
    /// routines of the driver.
    link: Cell<Option<NonNull<Link>>>,
    output: Cell<Option<Pin<&'static super::block::EndpointBlock>>>,
    places: [Place; N],
    completed: TransferCompleted,
    /// The routine of the transfers when they are not with the outlet.
    previous: Cell<Option<TransferCompleted>>,

    _driver: PhantomData<fn() -> D>,
    _pinned: PhantomPinned,
}

// SAFETY: the queue has a lock. The buffers in it are only memory. Only the
// routines of the driver use the rest, which run on one hardware thread, one
// at a time.
unsafe impl<D, const N: usize> Sync for Outlet<D, N> {}

/// A transfer of the outlet, for the routines of the driver.
struct Place {
    block: Cell<Option<Pin<&'static TransferBlock>>>,
    /// The kernel has it.
    is_running: Cell<bool>,
}

/// What the senders use.
struct Queue<const N: usize> {
    is_open: bool,
    capacity: usize,
    /// Of the endpoint, while the outlet is open.
    packet_size: Option<PacketSize>,
    buffers: [Buffer; N],
    /// The buffer for the next data. They are used one after the other, so
    /// the data goes out in its order.
    next_filled: usize,
    /// The first buffer that is filled and not started.
    next_started: usize,
    /// How many are filled and not started.
    waiting: usize,
}

#[derive(Clone, Copy)]
struct Buffer {
    start: *mut u8,
    length: usize,
    /// From the copy until the device has it.
    is_used: bool,
}

// SAFETY: the buffers are physical memory, which every thread can use. Who has
// the lock writes to those that are not used, and nobody else does.
unsafe impl<const N: usize> Send for Queue<N> {}

impl<D, const N: usize> Outlet<D, N>
where
    D: Sender + DriverStatic,
{
    /// For [`usb::outlet!`](super::outlet!).
    ///
    /// # Safety
    ///
    /// The outlet is a static, `routine` runs its [`run`](Self::run), and
    /// `completed` its [`completed`](Self::completed).
    #[doc(hidden)]
    pub const unsafe fn new(routine: DeferredRoutine, completed: TransferCompleted) -> Self {
        const {
            assert!(
                N != 0 && N <= D::LIMITS.transfers,
                "an outlet needs as many transfers in the `LIMITS` of the driver"
            );
        }

        Self {
            deferred: Deferred::new(routine),
            queue: SpinLock::new(Queue {
                is_open: false,
                capacity: 0,
                packet_size: None,
                buffers: [Buffer {
                    start: core::ptr::null_mut(),
                    length: 0,
                    is_used: false,
                }; N],
                next_filled: 0,
                next_started: 0,
                waiting: 0,
            }),
            link: Cell::new(None),
            output: Cell::new(None),
            places: [const {
                Place {
                    block: Cell::new(None),
                    is_running: Cell::new(false),
                }
            }; N],
            completed,
            previous: Cell::new(None),

            _driver: PhantomData,
            _pinned: PhantomPinned,
        }
    }

    /// Sends the parts, one after the other, as one transfer. It never waits,
    /// and can be called on every hardware thread, up to `DISPATCH_LEVEL`.
    ///
    /// The device knows the end of the data by a packet that is not full.
    /// The kernel sends no empty one. So when the length is a multiple of the
    /// packet size, add what the protocol allows. For one more byte there is
    /// [`send_short`](Self::send_short).
    ///
    /// `Ok` means that the data waits for the controller. When the device is
    /// unplugged before, it is dropped.
    pub fn send(&'static self, parts: &[&[u8]]) -> Result<(), SendError> {
        self.fill(parts, None)
    }

    /// As [`send`](Self::send), with the byte `pad` behind the data if the
    /// last packet would be full. It needs room in the transfer too.
    pub fn send_short(&'static self, parts: &[&[u8]], pad: u8) -> Result<(), SendError> {
        self.fill(parts, Some(pad))
    }

    fn fill(&'static self, parts: &[&[u8]], pad: Option<u8>) -> Result<(), SendError> {
        let length = parts
            .iter()
            .fold(0, |length: usize, part| length.saturating_add(part.len()));
        if length == 0 {
            return Err(SendError::NoData);
        }

        let mut queue = self.queue.lock();
        if !queue.is_open {
            return Err(SendError::Closed);
        }
        let pad = pad.filter(|_| {
            queue
                .packet_size
                .is_some_and(|size| length.is_multiple_of(size.bytes()))
        });
        let padded = length.saturating_add(usize::from(pad.is_some()));
        if padded > queue.capacity {
            return Err(SendError::TooLong(TooLong {
                length: padded,
                capacity: queue.capacity,
            }));
        }
        let place = queue.next_filled;
        let buffer = &mut queue.buffers[place];
        if buffer.is_used {
            return Err(SendError::Full);
        }

        let mut offset = 0;
        for part in parts {
            // SAFETY: the buffer has room for all parts, and is no part
            // itself: it is physical memory that no reference leads to while
            // the outlet has it. Nobody uses it, and others need the lock.
            unsafe {
                core::ptr::copy_nonoverlapping(part.as_ptr(), buffer.start.add(offset), part.len());
            }
            offset += part.len();
        }
        if let Some(pad) = pad {
            // SAFETY: as above.
            unsafe { buffer.start.add(offset).write(pad) };
        }
        buffer.length = padded;
        buffer.is_used = true;
        queue.next_filled = (place + 1) % N;
        queue.waiting += 1;

        // With the lock, so none comes after the close.
        self.deferred.request();

        Ok(())
    }

    /// Takes `N` transfers and the endpoint, which stay with the outlet.
    pub(super) fn open(
        &'static self,
        link: NonNull<Link>,
        transfers: Pin<&'static [TransferBlock]>,
        output: Output<D>,
    ) -> Result<OpenOutlet<D, N>, NotOpened<D>> {
        // The removal of the other device would close the endpoint.
        if !core::ptr::eq(output.block().link(), link.as_ptr()) {
            return Err(NotOpened {
                output,
                reason: OutletReason::OtherDevice,
            });
        }
        // Transfers of the last device can still run.
        let is_used = self.link.get().is_some()
            || self.places.iter().any(|place| place.block.get().is_some());
        if is_used {
            return Err(NotOpened {
                output,
                reason: OutletReason::InUse,
            });
        }
        let free = pinned::elements(transfers).filter(|block| block.is_free());
        if free.count() < N {
            return Err(NotOpened {
                output,
                reason: OutletReason::NoFreeTransfers { needed: N },
            });
        }

        self.deferred.prepare();
        self.link.set(Some(link));
        self.output.set(Some(output.block()));

        let mut queue = self.queue.lock();
        let free = pinned::elements(transfers).filter(|block| block.is_free());
        for ((place, buffer), block) in self.places.iter().zip(&mut queue.buffers).zip(free) {
            block.take();
            self.previous.set(block.set_routine(Some(self.completed)));
            place.block.set(Some(block));
            *buffer = Buffer {
                start: block
                    .buffer()
                    .map_or(core::ptr::null_mut(), NonNull::as_ptr),
                length: 0,
                is_used: false,
            };
        }
        queue.capacity = D::LIMITS.transfer_size;
        queue.packet_size = output.block().packet_size();
        queue.next_filled = 0;
        queue.next_started = 0;
        queue.waiting = 0;
        queue.is_open = true;
        drop(queue);

        Ok(OpenOutlet {
            outlet: self,
            output,
        })
    }

    /// The deferred routine: starts what is filled.
    ///
    /// # Safety
    ///
    /// The kernel calls, on the hardware thread of the other routines of the
    /// driver.
    #[doc(hidden)]
    pub unsafe fn run(&'static self) {
        for _ in 0..N {
            let Some((index, length)) = self.queue.lock().start_next() else {
                return;
            };
            let place = &self.places[index];
            let (Some(block), Some(output)) = (place.block.get(), self.output.get()) else {
                return;
            };

            block.set_filled(length as u32);
            let run = Run {
                length: length as u32,
                input: false,
            };
            let is_started = output.start(block, run);
            place.is_running.set(is_started);
            if !is_started {
                // The device was removed. The close takes the transfers back,
                // but a driver can have kept the handle.
                self.queue.lock().is_open = false;
            }
        }
    }

    /// The completion routine of the transfers.
    ///
    /// # Safety
    ///
    /// The kernel calls, with a transfer of this outlet, which it gives back,
    /// on the hardware thread of the other routines of the driver.
    #[doc(hidden)]
    pub unsafe fn completed(&'static self, transfer: NonNull<AsyncTransfer>, status: NtStatus) {
        // SAFETY: the kernel has the transfer from a block of the driver.
        let ended = unsafe { TransferBlock::from_raw(transfer) };
        let Some(index) = self.places.iter().position(|place| {
            place
                .block
                .get()
                .is_some_and(|block| core::ptr::eq(&*block, &*ended))
        }) else {
            return;
        };

        self.places[index].is_running.set(false);
        let Some(link) = self.link.get() else {
            self.release(index);
            return;
        };

        self.queue.lock().buffers[index].is_used = false;
        if let Err(failure) = Failure::check(status) {
            // SAFETY: by the caller, and there is no reference to the driver
            // or a device here. The device of the link has the outlet open.
            unsafe {
                D::with_device(link.as_ptr(), |driver, device| {
                    driver.send_failed(device, failure);
                });
            }
        }
    }

    /// Gives a transfer that does not run back to the device.
    fn release(&self, index: usize) {
        if let Some(block) = self.places[index].block.take() {
            block.set_routine(self.previous.get());
            block.release();
        }
    }

    /// The transfers that run come back later, when the endpoint is closed.
    fn close(&'static self) {
        self.queue.lock().is_open = false;

        self.link.set(None);
        self.output.set(None);
        for (index, place) in self.places.iter().enumerate() {
            if !place.is_running.get() {
                self.release(index);
            }
        }
    }
}

impl<const N: usize> Queue<N> {
    /// The buffer to start, with its length.
    fn start_next(&mut self) -> Option<(usize, usize)> {
        if self.waiting == 0 {
            return None;
        }

        let index = self.next_started;
        self.next_started = (index + 1) % N;
        self.waiting -= 1;

        Some((index, self.buffers[index].length))
    }
}

impl<D, const N: usize> fmt::Debug for Outlet<D, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Outlet").finish_non_exhaustive()
    }
}

/// An [`Outlet`] that a device has open, with the endpoint. Dropping it closes
/// both. What waits is dropped, and what runs is cancelled. The next device
/// begins with an empty outlet.
pub struct OpenOutlet<D, const N: usize>
where
    D: Sender + DriverStatic,
{
    outlet: &'static Outlet<D, N>,
    output: Output<D>,
}

impl<D, const N: usize> OpenOutlet<D, N>
where
    D: Sender + DriverStatic,
{
    /// The endpoint. The driver can send its own transfers on it too.
    pub fn output(&self) -> &Endpoint<D, Out> {
        &self.output
    }
}

impl<D, const N: usize> Drop for OpenOutlet<D, N>
where
    D: Sender + DriverStatic,
{
    fn drop(&mut self) {
        self.outlet.close();
    }
}

impl<D, const N: usize> fmt::Debug for OpenOutlet<D, N>
where
    D: Sender + DriverStatic,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenOutlet")
            .field("output", &self.output)
            .finish_non_exhaustive()
    }
}

/// An outlet that was not opened. It has the endpoint.
pub struct NotOpened<D: Driver> {
    pub output: Output<D>,
    pub reason: OutletReason,
}

impl<D> fmt::Debug for NotOpened<D>
where
    D: Driver,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NotOpened")
            .field("output", &self.output)
            .field("reason", &self.reason)
            .finish()
    }
}

impl<D> fmt::Display for NotOpened<D>
where
    D: Driver,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.reason.fmt(f)
    }
}

impl<D> core::error::Error for NotOpened<D> where D: Driver {}

/// Why an outlet was not opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OutletReason {
    /// The endpoint is one of another device.
    OtherDevice,
    /// Another device has it open, or its last transfers have not ended.
    InUse,
    /// The driver holds too many transfers of the device itself.
    NoFreeTransfers { needed: usize },
}

impl fmt::Display for OutletReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OtherDevice => f.write_str("the endpoint is one of another device"),
            Self::InUse => f.write_str("another device has the outlet open"),
            Self::NoFreeTransfers { needed } => {
                write!(f, "the device has not {needed} free transfers")
            }
        }
    }
}

/// Why data was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SendError {
    /// No device has the outlet open.
    Closed,
    /// All transfers of the outlet are filled or run.
    Full,
    /// There is nothing to send.
    NoData,
    TooLong(TooLong),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("no device has the outlet open"),
            Self::Full => f.write_str("all transfers of the outlet are in use"),
            Self::NoData => f.write_str("there is no data"),
            Self::TooLong(error) => error.fmt(f),
        }
    }
}

impl core::error::Error for SendError {}

/// Defines an [`Outlet`] as a static. Import it as `usb::outlet!`:
///
/// ```text
/// usb::outlet! {
///     static FRAMES: Outlet<Ethernet, 16>;
/// }
/// ```
#[macro_export]
macro_rules! usb_outlet {
    ($(#[$attribute:meta])* $vis:vis static $name:ident: Outlet<$driver:ty, $transfers:tt>;) => {
        $(#[$attribute])*
        $vis static $name: $crate::usb::Outlet<$driver, { $transfers }> = {
            use ::core::ptr::NonNull;

            use $crate::usb::raw;

            // SAFETY of both: only the kernel has these routines.
            unsafe extern "C" fn run(
                _call: NonNull<$crate::sys::xboxkrnl::Kdpc>,
                _context: *mut ::core::ffi::c_void,
                _argument1: u32,
                _argument2: u32,
            ) {
                unsafe { $name.run() }
            }

            unsafe extern "C" fn completed(
                transfer: NonNull<raw::AsyncTransfer>,
                status: $crate::sys::status::NtStatus,
            ) {
                unsafe { $name.completed(transfer, status) }
            }

            // SAFETY: this is the static, and the routines are those of it.
            unsafe {
                $crate::usb::Outlet::new(
                    $crate::__entry!(raw::DeferredRoutine, run),
                    $crate::__entry!(raw::TransferCompleted, completed),
                )
            }
        };
    };
}
