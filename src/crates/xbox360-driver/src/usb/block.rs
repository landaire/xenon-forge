//! The blocks whose addresses the kernel has: close requests and transfers.
//!
//! They lie in the static [`Storage`](super::Storage) of a driver, are
//! `!Unpin` and are only reached as `Pin<&'static _>`, so nothing can move or
//! free them. Both the kernel and the handles of the driver refer to a
//! block, so its fields are cells and no `&mut` to a block exists. The
//! kernel writes to one only in functions that the driver calls and between
//! the routines of the driver, on the same hardware thread, so the accesses
//! need no atomic operations.

use core::cell::Cell;
use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::marker::PhantomPinned;
use core::pin::Pin;
use core::ptr::NonNull;

use super::code::EndpointAddress;
use super::code::LittleEndian16;
use super::code::PacketSize;
use super::code::TransferType;
use super::pinned;
use super::raw::AsyncRequest;
use super::raw::AsyncTransfer;
use super::raw::ControlTransfer;
use super::raw::DeviceNode;
use super::raw::EndpointClosed;
use super::raw::RawEndpointDescriptor;
use super::raw::SetupPacket;
use super::raw::TransferCompleted;
use crate::Failure;
use crate::kernel;

/// The start of a device's slot, by which its blocks find the device.
#[repr(C)]
pub struct Link {
    /// `None` while the slot has no device. An open endpoint has a node.
    pub(super) node: Cell<Option<NonNull<DeviceNode>>>,
    /// How many mailboxes the device has open. What comes through one is for
    /// this device, so the next one gets another slot until they are closed.
    pub(super) mailboxes: Cell<u32>,
    _pinned: PhantomData<PhantomPinned>,
}

impl Link {
    pub(super) const fn new() -> Self {
        Self {
            node: Cell::new(None),
            mailboxes: Cell::new(0),
            _pinned: PhantomData,
        }
    }

    pub(super) fn is_free(&self) -> bool {
        self.node.get().is_none() && self.mailboxes.get() == 0
    }
}

/// Who uses an endpoint block. It is free when nobody does.
#[derive(Clone, Copy, PartialEq, Eq)]
struct EndpointState(u8);

impl EndpointState {
    const FREE: Self = Self(0);
    /// An [`Endpoint`](super::Endpoint) owns the block.
    const HELD: Self = Self(1);
    const OPEN: Self = Self(2);
    /// The kernel has the close request.
    const CLOSING: Self = Self(4);

    const fn contains(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

/// An endpoint and the request to close it.
#[repr(C)]
pub struct EndpointBlock {
    /// First: the kernel gives its address to the completion routine.
    close: UnsafeCell<AsyncRequest>,
    packet_size: Cell<Option<PacketSize>>,
    address: Cell<EndpointAddress>,
    state: Cell<EndpointState>,
    _pinned: PhantomPinned,
}

impl EndpointBlock {
    pub(super) const fn new() -> Self {
        Self {
            close: UnsafeCell::new(AsyncRequest::new()),
            packet_size: Cell::new(None),
            address: Cell::new(EndpointAddress::DEFAULT),
            state: Cell::new(EndpointState::FREE),
            _pinned: PhantomPinned,
        }
    }

    /// `link` is valid for the life of the block.
    pub(super) fn prepare(&self, link: NonNull<Link>, routine: EndpointClosed) {
        // SAFETY: nothing else refers to the request before the registration.
        let close = unsafe { &mut *self.close.get() };

        close.context = link.as_ptr();
        close.routine = Some(routine);
    }

    /// The block of a request that the kernel gives back.
    ///
    /// # Safety
    ///
    /// The request is that of an [`EndpointBlock`] in a static, and the
    /// pointer comes from [`EndpointBlock::request`].
    pub(super) unsafe fn from_request(request: NonNull<AsyncRequest>) -> Pin<&'static Self> {
        // SAFETY: by the caller; the request is the first field of a block.
        unsafe { pinned::from_address(request.as_ptr()) }
    }

    /// The address that the kernel gets.
    fn request(self: Pin<&'static Self>) -> NonNull<AsyncRequest> {
        pinned::address(self)
    }

    pub(super) fn link(&self) -> *const Link {
        // SAFETY: the kernel changes only its own fields of a request, and
        // not while the driver runs.
        unsafe { (*self.close.get()).context }
    }

    /// The node of the device while the endpoint is open.
    fn open_node(&self) -> Option<NonNull<DeviceNode>> {
        if !self.state.get().contains(EndpointState::OPEN) {
            return None;
        }

        // SAFETY: `prepare` stored the address of a link that is as static
        // as this block.
        unsafe { (*self.link()).node.get() }
    }

    pub(super) fn is_free(&self) -> bool {
        self.state.get() == EndpointState::FREE
    }

    /// Whether the kernel knows the endpoint or its close request.
    pub(super) fn is_in_kernel(&self) -> bool {
        self.state
            .get()
            .contains(EndpointState::OPEN.with(EndpointState::CLOSING))
    }

    pub(super) fn address(&self) -> EndpointAddress {
        self.address.get()
    }

    pub(super) fn packet_size(&self) -> Option<PacketSize> {
        self.packet_size.get()
    }

    /// Opens an endpoint in this free block, which then belongs to a handle.
    pub(super) fn open(
        &self,
        node: NonNull<DeviceNode>,
        descriptor: &RawEndpointDescriptor,
        transfer_type: TransferType,
        packet_size: PacketSize,
    ) -> Result<(), Failure> {
        // SAFETY: the node is that of a device which is offered or served,
        // and the kernel writes the endpoint before it returns.
        Failure::check(unsafe {
            kernel::UsbdOpenEndpoint(
                node,
                transfer_type as u32,
                u32::from(descriptor.address),
                packet_size.bytes() as u32,
                u32::from(descriptor.interval),
                &raw mut (*self.close.get()).endpoint,
            )
        })?;

        self.packet_size.set(Some(packet_size));
        self.address.set(EndpointAddress::new(descriptor.address));
        self.state
            .set(EndpointState::OPEN.with(EndpointState::HELD));

        Ok(())
    }

    /// Opens the default endpoint of the device, which has no handle.
    pub(super) fn open_default(&self, node: NonNull<DeviceNode>) {
        // SAFETY: as in `open`.
        let status =
            unsafe { kernel::UsbdOpenDefaultEndpoint(node, &raw mut (*self.close.get()).endpoint) };

        // Without the endpoint every control transfer is refused.
        if status.is_success() {
            self.state.set(EndpointState::OPEN);
        }
    }

    /// Starts the close if the endpoint is open. It does not wait: the
    /// request is the kernel's until the completion routine calls
    /// [`EndpointBlock::closed`].
    pub(super) fn close(self: Pin<&'static Self>) {
        let Some(node) = self.start_close() else {
            return;
        };

        // SAFETY: the endpoint is open on this node, and the request stays in
        // place for ever.
        unsafe { kernel::UsbdQueueCloseEndpoint(node, self.request()) };
    }

    /// As [`EndpointBlock::close`], for the default endpoint, which stays
    /// open for the kernel: it ends the transfers of the device.
    pub(super) fn close_default(self: Pin<&'static Self>) {
        let Some(node) = self.start_close() else {
            return;
        };

        // SAFETY: as in `close`.
        unsafe { kernel::UsbdQueueCloseDefaultEndpoint(node, self.request()) };
    }

    fn start_close(&self) -> Option<NonNull<DeviceNode>> {
        let node = self.open_node()?;
        let state = self.state.get().without(EndpointState::OPEN);
        self.state.set(state.with(EndpointState::CLOSING));

        Some(node)
    }

    /// The kernel has closed the endpoint and gave the request back.
    pub(super) fn closed(&self) {
        self.state
            .set(self.state.get().without(EndpointState::CLOSING));
    }

    /// The handle ends.
    pub(super) fn release(self: Pin<&'static Self>) {
        self.state
            .set(self.state.get().without(EndpointState::HELD));
        self.close();
    }

    /// Lets the endpoint run again after a failed transfer.
    pub(super) fn reset(&self) {
        let Some(node) = self.open_node() else {
            return;
        };

        // SAFETY: the kernel writes the field only when it opens the endpoint.
        if let Some(endpoint) = unsafe { (*self.close.get()).endpoint } {
            // SAFETY: the endpoint is open on this node.
            unsafe { kernel::UsbdResetEndpoint(node, endpoint) };
        }
    }

    /// Gives a transfer to the kernel. `false`, and the block stays the
    /// caller's, if the endpoint is not open.
    pub(super) fn start(&self, transfer: Pin<&'static TransferBlock>, run: Run) -> bool {
        let Some(node) = self.open_node() else {
            return false;
        };

        transfer.endpoint.set(Some(self.address.get()));
        let raw = transfer.raw();

        // SAFETY: the caller owns the block, so the kernel does not have it.
        // The endpoint is open on the node. The block and its buffer stay in
        // place for ever, and nobody has a reference to the buffer: the
        // handle, which gives them out, ends with this call.
        unsafe {
            let fields = raw.as_ptr();
            (*fields).context = self.link();
            (*fields).endpoint = (*self.close.get()).endpoint;
            (*fields).allow_short = run.input;
            // Only a control transfer has no data, and then no buffer.
            (*fields).buffer = if run.length == 0 {
                None
            } else {
                transfer.buffer.get()
            };
            (*fields).length = run.length;
            // The driver of a high-speed controller cancels without a count,
            // and the last one would stay.
            (*fields).completed = 0;
            kernel::UsbdQueueAsyncTransfer(node, raw);
        }

        true
    }
}

/// What a transfer does when it is started.
#[derive(Clone, Copy)]
pub(super) struct Run {
    pub length: u32,
    /// The controller writes to the buffer.
    pub input: bool,
}

/// A transfer, with a buffer in physical memory.
#[repr(C)]
pub struct TransferBlock {
    /// First: the kernel gives its address to the completion routine.
    request: UnsafeCell<ControlTransfer>,
    buffer: Cell<Option<NonNull<u8>>>,
    capacity: Cell<u32>,
    /// Of the last run since the block was free.
    endpoint: Cell<Option<EndpointAddress>>,
    /// A [`Transfer`](super::Transfer) or the kernel has the block.
    held: Cell<bool>,
    _pinned: PhantomPinned,
}

impl TransferBlock {
    pub(super) const fn new() -> Self {
        Self {
            request: UnsafeCell::new(ControlTransfer::new()),
            buffer: Cell::new(None),
            capacity: Cell::new(0),
            endpoint: Cell::new(None),
            held: Cell::new(false),
            _pinned: PhantomPinned,
        }
    }

    /// `buffer` is valid for `capacity` bytes for the life of the block, and
    /// no other block has it.
    pub(super) fn prepare(&self, buffer: NonNull<u8>, capacity: u32, routine: TransferCompleted) {
        self.buffer.set(Some(buffer));
        self.capacity.set(capacity);

        // SAFETY: nothing else refers to the request before the registration.
        unsafe { (*self.request.get()).transfer.routine = Some(routine) };
    }

    /// Another completion routine, only for the owner. Returns the last one.
    pub(super) fn set_routine(
        &self,
        routine: Option<TransferCompleted>,
    ) -> Option<TransferCompleted> {
        // SAFETY: the owner of the block calls, so the kernel does not have it.
        unsafe { core::mem::replace(&mut (*self.request.get()).transfer.routine, routine) }
    }

    /// The block of a transfer that the kernel gives back.
    ///
    /// # Safety
    ///
    /// The transfer is that of a [`TransferBlock`] in a static, and the
    /// pointer comes from [`TransferBlock::raw`].
    pub(super) unsafe fn from_raw(raw: NonNull<AsyncTransfer>) -> Pin<&'static Self> {
        // SAFETY: by the caller; the transfer is the first field of a block.
        unsafe { pinned::from_address(raw.as_ptr()) }
    }

    /// The address that the kernel gets.
    fn raw(self: Pin<&'static Self>) -> NonNull<AsyncTransfer> {
        pinned::address(self)
    }

    /// The kernel gave the block back. Bytes after those that were asked for
    /// may be without a value, so a count above that is not believed.
    pub(super) fn ended(&self) {
        // SAFETY: the kernel is done with the request.
        let transfer = unsafe { &mut (*self.request.get()).transfer };

        transfer.completed = transfer.completed.min(transfer.length);
    }

    pub(super) fn is_free(&self) -> bool {
        !self.held.get()
    }

    /// Marks the free block as owned.
    pub(super) fn take(&self) {
        self.held.set(true);
        self.endpoint.set(None);
        self.set_filled(0);
    }

    pub(super) fn release(&self) {
        self.held.set(false);
    }

    pub(super) fn buffer(&self) -> Option<NonNull<u8>> {
        self.buffer.get()
    }

    pub(super) fn capacity(&self) -> u32 {
        self.capacity.get()
    }

    pub(super) fn endpoint(&self) -> Option<EndpointAddress> {
        self.endpoint.get()
    }

    /// The bytes at the start of the buffer that hold data: those that the
    /// last run moved, or that the driver wrote after it.
    ///
    /// Only for the owner: the kernel changes the count while it runs.
    pub(super) fn filled(&self) -> u32 {
        // SAFETY: the owner of the block calls, so the kernel does not have it.
        unsafe { (*self.request.get()).transfer.completed }
    }

    /// As [`TransferBlock::filled`], only for the owner. The length is not
    /// above the capacity.
    pub(super) fn set_filled(&self, length: u32) {
        // SAFETY: as in `filled`.
        unsafe { (*self.request.get()).transfer.completed = length };
    }

    /// As [`TransferBlock::filled`], only for the owner.
    pub(super) fn setup(&self) -> SetupPacket {
        // SAFETY: as in `filled`.
        unsafe { (*self.request.get()).setup }
    }

    /// As [`TransferBlock::filled`], only for the owner.
    pub(super) fn set_setup(&self, setup: SetupPacket) {
        // SAFETY: as in `filled`.
        unsafe { (*self.request.get()).setup = setup };
    }
}

impl SetupPacket {
    pub(super) const fn new(
        request_type: u8,
        request: u8,
        value: u16,
        index: u16,
        length: u16,
    ) -> Self {
        Self {
            request_type,
            request,
            value: LittleEndian16::new(value),
            index: LittleEndian16::new(index),
            length: LittleEndian16::new(length),
        }
    }
}
