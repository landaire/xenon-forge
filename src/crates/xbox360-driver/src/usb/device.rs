//! A device as the driver sees it: first an offer, then a connection.

use core::fmt;
use core::num::NonZeroU16;
use core::ops::Deref;
use core::ops::DerefMut;
use core::pin::Pin;
use core::ptr::NonNull;

use xbox360_sys::status::NtStatus;

use super::block::EndpointBlock;
use super::block::Link;
use super::block::Run;
use super::block::TransferBlock;
use super::code::Direction;
use super::code::RequestCode;
use super::code::TransferType;
use super::descriptor::DeviceDescriptor;
use super::descriptor::EndpointDescriptor;
use super::driver::Driver;
use super::driver::DriverStatic;
use super::handle::Endpoint;
use super::handle::NotStarted;
use super::handle::Output;
use super::handle::Reason;
use super::handle::TooLong;
use super::handle::Transfer;
use super::mailbox::Mailbox;
use super::mailbox::OpenMailbox;
use super::mailbox::Receiver;
use super::outlet::NotOpened;
use super::outlet::OpenOutlet;
use super::outlet::Outlet;
use super::outlet::Sender;
use super::raw::DeviceNode;
use super::raw::RawEndpointDescriptor;
use super::raw::SetupPacket;
use super::timer::Timer;
use super::timer::TimerBlock;
use crate::Failure;
use crate::kernel;
use crate::pinned;

/// The blocks of one device, and its node while a routine of the driver runs.
#[derive(Clone, Copy)]
pub(super) struct Blocks {
    pub link: NonNull<Link>,
    pub node: NonNull<DeviceNode>,
    /// For requests, if the driver makes any.
    pub default: Option<Pin<&'static EndpointBlock>>,
    pub endpoints: Pin<&'static [EndpointBlock]>,
    pub transfers: Pin<&'static [TransferBlock]>,
    pub timers: Pin<&'static [TimerBlock]>,
}

impl Blocks {
    /// For the driver of the blocks.
    fn transfer<D>(&self) -> Option<Transfer<D>>
    where
        D: Driver,
    {
        let block = pinned::elements(self.transfers).find(|block| block.is_free())?;
        block.take();

        Some(Transfer::new(block))
    }

    /// For the driver of the blocks.
    fn timer<D>(&self) -> Option<Timer<D>>
    where
        D: Driver,
    {
        const {
            assert!(
                D::LIMITS.timers != 0,
                "set `timers` in the `LIMITS` of the driver"
            );
        }

        let block = pinned::elements(self.timers).find(|block| block.is_free())?;
        block.take();

        Some(Timer::new(block))
    }

    fn open(
        &self,
        descriptor: &RawEndpointDescriptor,
        limit: usize,
    ) -> Result<Pin<&'static EndpointBlock>, OpenError> {
        // The kernel would take the transfers of a driver for something else
        // on endpoints of the other types.
        let attributes = descriptor.attributes;
        let Some(transfer_type) = TransferType::from_attributes(attributes) else {
            return Err(OpenError::TransferType { attributes });
        };

        // The kernel would not return from a transfer to an endpoint with
        // packets of 0 bytes.
        let field = descriptor.max_packet_size.get();
        let packet_size = match super::code::PacketSize::from_field(field) {
            Some(size) if size.bytes() <= limit => size,
            _ => return Err(OpenError::PacketSize { field, limit }),
        };

        let Some(block) = pinned::elements(self.endpoints).find(|block| block.is_free()) else {
            return Err(OpenError::NoFreeEndpoint {
                limit: self.endpoints.len(),
            });
        };
        block
            .open(self.node, descriptor, transfer_type, packet_size)
            .map_err(OpenError::Kernel)?;

        Ok(block)
    }
}

/// A device that [`Driver::supports`] has claimed.
///
/// [`Offer::accept`] makes the driver serve it. When an offer is dropped
/// instead, the driver refuses the device, and what it opened is closed. The
/// kernel gets the answer when [`Driver::add`] returns, and always gets one.
///
/// The kernel may free a refused device at once, which nothing may use then.
/// So a device for which an endpoint was opened stays with the driver until it
/// is unplugged, without function. It takes one of [`Limits::devices`]. No
/// other driver misses it: the kernel asks none after `supports` said yes.
///
/// [`Limits::devices`]: super::Limits::devices
///
/// A driver cannot answer later. While an offer is open, the kernel sets up
/// no other device of the controller, and a kernel for development stops 15
/// seconds after the start of the controllers. If the device is unplugged
/// before a late answer, the kernel removes its other interfaces twice. So a
/// device that must be asked something first is accepted, and stays without
/// function if the reply does not suit.
pub struct Offer<'a, D: Driver> {
    pub(super) blocks: Blocks,
    pub(super) device: &'a mut Option<D::Device>,
}

impl<'a, D> Offer<'a, D>
where
    D: Driver,
{
    /// The descriptor, which is gone after the offer.
    pub fn descriptor(&self) -> &DeviceDescriptor {
        // SAFETY: the node is on offer, and the kernel keeps the descriptor
        // until the answer, which follows after the end of `self`.
        unsafe { kernel::UsbdGetDeviceDescriptor(self.blocks.node).as_ref() }
    }

    /// The descriptor of the endpoint `index`, from 0, of those of the
    /// interface that have this type and the direction `Dir`. It is gone
    /// after the offer.
    pub fn endpoint<Dir>(
        &self,
        transfer_type: TransferType,
        index: u32,
    ) -> Option<&EndpointDescriptor<Dir>>
    where
        Dir: Direction,
    {
        // SAFETY: as in `descriptor`.
        let raw = unsafe {
            kernel::UsbdGetEndpointDescriptor(
                self.blocks.node,
                index,
                transfer_type as u32,
                u32::from(<Dir as super::code::sealed::Direction>::RAW),
            )?
            .as_ref()
        };

        EndpointDescriptor::from_raw(raw)
    }

    /// Opens an endpoint of the device.
    pub fn open<Dir>(
        &self,
        descriptor: &EndpointDescriptor<Dir>,
    ) -> Result<Endpoint<D, Dir>, OpenError>
    where
        Dir: Direction,
    {
        self.blocks
            .open(descriptor.raw(), D::LIMITS.transfer_size)
            .map(Endpoint::new)
    }

    /// A transfer of the device that is free.
    pub fn transfer(&self) -> Option<Transfer<D>> {
        self.blocks.transfer()
    }

    /// A timer of the device that is free. The driver needs
    /// [`Limits::timers`](super::Limits::timers).
    pub fn timer(&self) -> Option<Timer<D>> {
        self.blocks.timer()
    }

    /// Opens a mailbox for the device. `None` when another device has it open.
    pub fn mailbox<M, const N: usize>(
        &self,
        mailbox: &'static Mailbox<D, M, N>,
    ) -> Option<OpenMailbox<D, M, N>>
    where
        D: Receiver<M> + DriverStatic,
        M: Send + 'static,
    {
        mailbox.open(self.blocks.link)
    }

    /// Opens an outlet that sends to `output`, with `N` of the device's free
    /// transfers.
    pub fn outlet<const N: usize>(
        &self,
        outlet: &'static Outlet<D, N>,
        output: Output<D>,
    ) -> Result<OpenOutlet<D, N>, NotOpened<D>>
    where
        D: Sender + DriverStatic,
    {
        outlet.open(self.blocks.link, self.blocks.transfers, output)
    }

    /// Serves the device, with `device` as the driver's part of it.
    pub fn accept(self, device: D::Device) -> Connection<'a, D> {
        if let Some(endpoint) = self.blocks.default {
            endpoint.open_default(self.blocks.node);
        }

        Connection {
            blocks: self.blocks,
            device: self.device.insert(device),
        }
    }
}

/// A device that the driver serves. It dereferences to the driver's part of
/// it, which is dropped after the removal, when the kernel has closed the
/// endpoints of the device.
pub struct Connection<'a, D: Driver> {
    pub(super) blocks: Blocks,
    pub(super) device: &'a mut D::Device,
}

/// The most bytes of a request. The kernel's driver of high-speed controllers
/// takes the data of one in a single descriptor for five pages of 4 KiB, and a
/// buffer may start at any byte of the first.
const REQUEST_LIMIT: usize = 0x4000;

impl<D> Connection<'_, D>
where
    D: Driver,
{
    /// Opens an endpoint of the device, such as one of an alternate setting
    /// that the driver has selected. Its descriptor is in the device's
    /// configuration ([`descriptors`](super::descriptors)).
    pub fn open<Dir>(
        &self,
        descriptor: &EndpointDescriptor<Dir>,
    ) -> Result<Endpoint<D, Dir>, OpenError>
    where
        Dir: Direction,
    {
        self.blocks
            .open(descriptor.raw(), D::LIMITS.transfer_size)
            .map(Endpoint::new)
    }

    /// A transfer of the device that is free.
    pub fn transfer(&self) -> Option<Transfer<D>> {
        self.blocks.transfer()
    }

    /// A timer of the device that is free. The driver needs
    /// [`Limits::timers`](super::Limits::timers).
    pub fn timer(&self) -> Option<Timer<D>> {
        self.blocks.timer()
    }

    /// Opens a mailbox for the device. `None` when another device has it open.
    pub fn mailbox<M, const N: usize>(
        &self,
        mailbox: &'static Mailbox<D, M, N>,
    ) -> Option<OpenMailbox<D, M, N>>
    where
        D: Receiver<M> + DriverStatic,
        M: Send + 'static,
    {
        mailbox.open(self.blocks.link)
    }

    /// Opens an outlet that sends to `output`, with `N` of the device's free
    /// transfers.
    pub fn outlet<const N: usize>(
        &self,
        outlet: &'static Outlet<D, N>,
        output: Output<D>,
    ) -> Result<OpenOutlet<D, N>, NotOpened<D>>
    where
        D: Sender + DriverStatic,
    {
        outlet.open(self.blocks.link, self.blocks.transfers, output)
    }

    /// Sends a request that asks the device for `length` bytes, which come
    /// into the transfer. At most 16 KiB. The driver needs
    /// [`Limits::control`].
    ///
    /// [`Limits::control`]: super::Limits::control
    pub fn request_data(
        &self,
        transfer: Transfer<D>,
        request: Request,
        length: NonZeroU16,
    ) -> Result<(), NotStarted<D>> {
        let too_long = TooLong {
            length: usize::from(length.get()),
            capacity: transfer.capacity().min(REQUEST_LIMIT),
        };
        if too_long.length > too_long.capacity {
            return Err(NotStarted {
                transfer,
                reason: Reason::TooLong(too_long),
            });
        }

        self.start_request(transfer, request, length.get(), true)
    }

    /// Sends a request with the data of the transfer, if it has any. At most
    /// 16 KiB. The driver needs [`Limits::control`].
    ///
    /// [`Limits::control`]: super::Limits::control
    pub fn request(&self, transfer: Transfer<D>, request: Request) -> Result<(), NotStarted<D>> {
        let too_long = TooLong {
            length: transfer.block().filled() as usize,
            capacity: REQUEST_LIMIT,
        };
        if too_long.length > too_long.capacity {
            return Err(NotStarted {
                transfer,
                reason: Reason::TooLong(too_long),
            });
        }

        self.start_request(transfer, request, too_long.length as u16, false)
    }

    fn start_request(
        &self,
        transfer: Transfer<D>,
        request: Request,
        length: u16,
        input: bool,
    ) -> Result<(), NotStarted<D>> {
        const DEVICE_TO_HOST: u8 = 0x80;

        const {
            assert!(
                D::LIMITS.control,
                "set `control` in the `LIMITS` of the driver"
            );
        }

        let direction = if input { DEVICE_TO_HOST } else { 0 };
        transfer.block().set_setup(SetupPacket::new(
            direction | request.kind as u8 | request.recipient as u8,
            request.code.raw(),
            request.value,
            request.index,
            length,
        ));
        let run = Run {
            length: u32::from(length),
            input,
        };

        NotStarted::check(match self.blocks.default {
            Some(endpoint) => transfer.start(endpoint, run),
            None => Some(transfer),
        })
    }
}

impl<D> Deref for Connection<'_, D>
where
    D: Driver,
{
    type Target = D::Device;

    fn deref(&self) -> &D::Device {
        self.device
    }
}

impl<D> DerefMut for Connection<'_, D>
where
    D: Driver,
{
    fn deref_mut(&mut self) -> &mut D::Device {
        self.device
    }
}

/// A request to the default endpoint of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub kind: RequestKind,
    pub recipient: Recipient,
    pub code: RequestCode,
    pub value: u16,
    /// The number of the interface or the address of the endpoint, if the
    /// request is for one.
    pub index: u16,
}

/// Who defines a [`Request`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Standard = 0x00,
    Class = 0x20,
    Vendor = 0x40,
}

/// The part of the device that a [`Request`] is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipient {
    Device = 0,
    Interface = 1,
    Endpoint = 2,
    Other = 3,
}

/// Why an endpoint was not opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OpenError {
    /// The endpoint is one for isochronous or control transfers.
    TransferType {
        /// `bmAttributes` of the endpoint.
        attributes: u8,
    },
    /// The packets are empty, or longer than a transfer.
    PacketSize {
        /// `wMaxPacketSize` of the endpoint.
        field: u16,
        /// [`Limits::transfer_size`](super::Limits::transfer_size).
        limit: usize,
    },
    /// The driver holds as many endpoints of the device as it may.
    NoFreeEndpoint {
        /// [`Limits::endpoints`](super::Limits::endpoints).
        limit: usize,
    },
    Kernel(Failure),
}

impl OpenError {
    /// The status of the kernel, or the one that fits best.
    pub const fn status(self) -> NtStatus {
        match self {
            Self::TransferType { .. } | Self::PacketSize { .. } => {
                Failure::INVALID_PARAMETER.status()
            }
            Self::NoFreeEndpoint { .. } => Failure::INSUFFICIENT_RESOURCES.status(),
            Self::Kernel(failure) => failure.status(),
        }
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TransferType { attributes } => {
                write!(
                    f,
                    "no bulk or interrupt endpoint: attributes {attributes:#04x}"
                )
            }
            Self::PacketSize { field, limit } => {
                write!(
                    f,
                    "packet size field {field:#06x} for transfers of {limit} bytes"
                )
            }
            Self::NoFreeEndpoint { limit } => {
                write!(f, "all {limit} endpoints of the device are in use")
            }
            Self::Kernel(failure) => failure.fmt(f),
        }
    }
}

impl core::error::Error for OpenError {}
