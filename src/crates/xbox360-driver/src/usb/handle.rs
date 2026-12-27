//! The handles by which a driver owns endpoints and transfers.

use core::fmt;
use core::marker::PhantomData;
use core::pin::Pin;

use super::block::EndpointBlock;
use super::block::Run;
use super::block::TransferBlock;
use super::code::Direction;
use super::code::EndpointAddress;
use super::code::In;
use super::code::Out;
use super::code::RequestCode;
use super::driver::Driver;

/// A transfer of the driver `D` that does not run, with its buffer.
///
/// To start it, give it to an [`Endpoint`] or to a
/// [`Connection`](super::Connection). It is gone then, and comes back to
/// [`Driver::completed`] when the controller is done with the buffer. A
/// transfer that is dropped can be taken again.
///
/// It runs only with the devices of its own driver, which gets it back and
/// whose limits its buffer has.
pub struct Transfer<D: Driver> {
    block: Pin<&'static TransferBlock>,
    _driver: PhantomData<fn() -> D>,
}

impl<D> Transfer<D>
where
    D: Driver,
{
    /// Makes a handle of a block of the driver that has none and that the
    /// kernel does not have.
    pub(super) fn new(block: Pin<&'static TransferBlock>) -> Self {
        Self {
            block,
            _driver: PhantomData,
        }
    }

    /// The block, which stays owned. The caller gives it to the kernel or to
    /// another handle.
    fn into_block(self) -> Pin<&'static TransferBlock> {
        let block = self.block;
        core::mem::forget(self);

        block
    }

    /// The bytes that the last run moved, or those of [`Transfer::fill`] since.
    pub fn data(&self) -> &[u8] {
        let Some(buffer) = self.block.buffer() else {
            return &[];
        };

        // SAFETY: the buffer has at least this many bytes, and the device or
        // `fill` wrote them. Nobody writes them now: the controller does so
        // only between the start and the completion of the transfer, when it
        // has no handle.
        unsafe { core::slice::from_raw_parts(buffer.as_ptr(), self.block.filled() as usize) }
    }

    /// As [`data`](Self::data), to be changed in place, for example by the
    /// system that gets a received frame.
    pub fn data_mut(&mut self) -> &mut [u8] {
        let Some(buffer) = self.block.buffer() else {
            return &mut [];
        };

        // SAFETY: as in `data`, and the handle is borrowed exclusively.
        unsafe { core::slice::from_raw_parts_mut(buffer.as_ptr(), self.block.filled() as usize) }
    }

    /// The bytes that the buffer can hold.
    pub fn capacity(&self) -> usize {
        self.block.capacity() as usize
    }

    /// Copies `data` to the buffer, in place of what it held.
    pub fn fill(&mut self, data: &[u8]) -> Result<(), TooLong> {
        let too_long = TooLong {
            length: data.len(),
            capacity: self.capacity(),
        };
        if data.len() > too_long.capacity {
            return Err(too_long);
        }
        let Some(buffer) = self.block.buffer() else {
            return Err(too_long);
        };

        // SAFETY: the buffer has room for the data, is not part of it, since
        // `data` cannot borrow from this transfer, and is not the
        // controller's while the transfer has a handle.
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), buffer.as_ptr(), data.len()) };
        self.block.set_filled(data.len() as u32);

        Ok(())
    }

    /// The endpoint of the last run, [`EndpointAddress::DEFAULT`] for a
    /// request. `None` if the transfer has not run since the driver took it.
    pub fn endpoint(&self) -> Option<EndpointAddress> {
        self.block.endpoint()
    }

    /// The request of the last run, if it was one.
    pub fn request(&self) -> Option<RequestCode> {
        if self.endpoint() != Some(EndpointAddress::DEFAULT) {
            return None;
        }

        Some(RequestCode::new(self.block.setup().request))
    }

    pub(super) fn block(&self) -> Pin<&'static TransferBlock> {
        self.block
    }

    /// Gives the transfer to `endpoint`, or back if that is not open. The
    /// endpoint is one of the same driver.
    pub(super) fn start(self, endpoint: Pin<&'static EndpointBlock>, run: Run) -> Option<Self> {
        let block = self.into_block();
        if endpoint.start(block, run) {
            return None;
        }

        Some(Self::new(block))
    }
}

impl<D> Drop for Transfer<D>
where
    D: Driver,
{
    fn drop(&mut self) {
        self.block.release();
    }
}

impl<D> fmt::Debug for Transfer<D>
where
    D: Driver,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transfer")
            .field("endpoint", &self.endpoint())
            .field("data", &self.data())
            .finish_non_exhaustive()
    }
}

/// An open endpoint of the driver `D` with the direction `Dir`.
///
/// Dropping it starts the close and does not wait for it. The transfers that
/// run on it end with [`Failure::CANCELLED`](crate::Failure::CANCELLED). Its
/// block is used again when the kernel has closed the endpoint.
pub struct Endpoint<D: Driver, Dir: Direction> {
    block: Pin<&'static EndpointBlock>,
    _kind: PhantomData<fn() -> (D, Dir)>,
}

/// An endpoint of the driver `D` on which the device sends.
pub type Input<D> = Endpoint<D, In>;

/// An endpoint of the driver `D` on which the device receives.
pub type Output<D> = Endpoint<D, Out>;

impl<D, Dir> Endpoint<D, Dir>
where
    D: Driver,
    Dir: Direction,
{
    /// Makes the handle of a block of the driver that was opened for it.
    pub(super) fn new(block: Pin<&'static EndpointBlock>) -> Self {
        Self {
            block,
            _kind: PhantomData,
        }
    }

    pub(super) fn block(&self) -> Pin<&'static EndpointBlock> {
        self.block
    }

    pub fn address(&self) -> EndpointAddress {
        self.block.address()
    }

    /// Lets transfers run again after one failed. The device has to forget
    /// the error too: send it [`RequestCode::CLEAR_FEATURE`] with the value 0
    /// and the address of the endpoint as the index.
    pub fn reset(&self) {
        self.block.reset();
    }
}

impl<D> Endpoint<D, In>
where
    D: Driver,
{
    /// Reads one packet. For data that comes in single packets, such as
    /// reports. After the device was removed, this and [`Endpoint::read`]
    /// only drop the transfer.
    pub fn read_packet(&self, transfer: Transfer<D>) {
        let Some(packet_size) = self.block.packet_size() else {
            return;
        };

        // It fits: `open` compared the size with the limit of the driver.
        self.start_read(transfer, packet_size.bytes() as u32);
    }

    /// Reads until the buffer is full or a packet comes that is not full.
    pub fn read(&self, transfer: Transfer<D>) {
        let capacity = transfer.block().capacity();

        self.start_read(transfer, capacity);
    }

    fn start_read(&self, transfer: Transfer<D>, length: u32) {
        let run = Run {
            length,
            input: true,
        };

        // No completion follows for a removed device, as for a transfer that
        // ran when it was removed.
        drop(transfer.start(self.block, run));
    }
}

impl<D> Endpoint<D, Out>
where
    D: Driver,
{
    /// Sends the data of the transfer.
    pub fn write(&self, transfer: Transfer<D>) -> Result<(), NotStarted<D>> {
        let length = transfer.block().filled();
        if length == 0 {
            return Err(NotStarted {
                transfer,
                reason: Reason::NoData,
            });
        }

        let run = Run {
            length,
            input: false,
        };
        NotStarted::check(transfer.start(self.block, run))
    }
}

impl<D, Dir> Drop for Endpoint<D, Dir>
where
    D: Driver,
    Dir: Direction,
{
    fn drop(&mut self) {
        self.block.release();
    }
}

impl<D, Dir> fmt::Debug for Endpoint<D, Dir>
where
    D: Driver,
    Dir: Direction,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Endpoint")
            .field("address", &self.address())
            .finish_non_exhaustive()
    }
}

/// More data than a transfer can take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLong {
    pub length: usize,
    /// Of the buffer, or of a request if that is less.
    pub capacity: usize,
}

impl fmt::Display for TooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { length, capacity } = self;

        write!(f, "{length} bytes for a transfer of {capacity}")
    }
}

impl core::error::Error for TooLong {}

/// A transfer that was not started.
pub struct NotStarted<D: Driver> {
    pub transfer: Transfer<D>,
    pub reason: Reason,
}

impl<D> NotStarted<D>
where
    D: Driver,
{
    /// The result of a start that gives the transfer back when the endpoint is
    /// not open.
    pub(super) fn check(returned: Option<Transfer<D>>) -> Result<(), Self> {
        match returned {
            None => Ok(()),
            Some(transfer) => Err(Self {
                transfer,
                reason: Reason::Removed,
            }),
        }
    }
}

impl<D> fmt::Debug for NotStarted<D>
where
    D: Driver,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NotStarted")
            .field("transfer", &self.transfer)
            .field("reason", &self.reason)
            .finish()
    }
}

impl<D> fmt::Display for NotStarted<D>
where
    D: Driver,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.reason.fmt(f)
    }
}

impl<D> core::error::Error for NotStarted<D> where D: Driver {}

/// Why a transfer was not started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// There is nothing to send.
    NoData,
    /// The transfer is too short for the data that the device is asked for,
    /// or the data too long for a request.
    TooLong(TooLong),
    /// The device was removed.
    Removed,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoData => f.write_str("the transfer has no data"),
            Self::TooLong(error) => error.fmt(f),
            Self::Removed => f.write_str("the device was removed"),
        }
    }
}
