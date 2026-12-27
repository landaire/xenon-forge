//! What a driver implements, and the static in which it lives.

use core::cell::Cell;
use core::cell::UnsafeCell;
use core::marker::PhantomPinned;
use core::num::NonZeroUsize;
use core::pin::Pin;
use core::ptr::NonNull;

use xbox360_sys::status::NtStatus;
use xbox360_sys::xboxkrnl::Boolean;
use xbox360_sys::xboxkrnl::Kdpc;

use super::block::EndpointBlock;
use super::block::Link;
use super::block::TransferBlock;
use super::descriptor::DeviceDescriptor;
use super::descriptor::InterfaceDescriptor;
use super::device::Blocks;
use super::device::Connection;
use super::device::Offer;
use super::handle::Transfer;
use super::raw::AddDevice;
use super::raw::AsyncRequest;
use super::raw::AsyncTransfer;
use super::raw::DeferredRoutine;
use super::raw::DeviceNode;
use super::raw::DriverObject;
use super::raw::EndpointClosed;
use super::raw::RemoveDevice;
use super::raw::SupportsDevice;
use super::raw::TransferCompleted;
use super::timer::TimerBlock;
use super::timer::TimerId;
use crate::Failure;
use crate::kernel;
use crate::memory::PhysicalMemory;
use crate::module::Module;
use crate::module::Prepared;
use crate::pinned;

/// How much a driver can serve at a time. The blocks for it are part of the
/// module, and the buffers of the transfers are allocated when it loads.
///
/// ```
/// # use xbox360_driver::usb::Limits;
/// const LIMITS: Limits = Limits::new(4).with_endpoints(2).with_transfers(3).with_timers(1);
/// # assert_eq!((LIMITS.devices, LIMITS.endpoints, LIMITS.transfers, LIMITS.timers), (4, 2, 3, 1));
/// ```
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct Limits {
    /// Devices, where each interface of a device counts.
    pub devices: usize,
    /// Endpoints of a device, without the default one.
    pub endpoints: usize,
    /// Transfers of a device.
    pub transfers: usize,
    /// Bytes in the buffer of a transfer. A packet of each endpoint has to
    /// fit.
    pub transfer_size: usize,
    /// Timers of a device.
    pub timers: usize,
    /// Whether the driver sends requests to the default endpoint
    /// ([`Connection::request`]).
    pub control: bool,
}

impl Limits {
    /// For `devices` at a time, each with one endpoint and one transfer of 64
    /// bytes, which is enough for the reports of a gamepad.
    pub const fn new(devices: usize) -> Self {
        Self {
            devices,
            endpoints: 1,
            transfers: 1,
            transfer_size: 64,
            timers: 0,
            control: false,
        }
    }

    /// Sets [`endpoints`](Self::endpoints).
    pub const fn with_endpoints(self, endpoints: usize) -> Self {
        Self { endpoints, ..self }
    }

    /// Sets [`transfers`](Self::transfers).
    pub const fn with_transfers(self, transfers: usize) -> Self {
        Self { transfers, ..self }
    }

    /// Sets [`transfer_size`](Self::transfer_size).
    pub const fn with_transfer_size(self, transfer_size: usize) -> Self {
        Self {
            transfer_size,
            ..self
        }
    }

    /// Sets [`timers`](Self::timers).
    pub const fn with_timers(self, timers: usize) -> Self {
        Self { timers, ..self }
    }

    /// Sets [`control`](Self::control).
    pub const fn with_control(self) -> Self {
        Self {
            control: true,
            ..self
        }
    }
}

/// A USB driver. [`usb::driver!`](super::driver!) defines what the kernel
/// needs of it, and [`module!`](crate::module!) registers it.
///
/// Every function but [`load`](Self::load), and the drop of a
/// [`Device`](Self::Device), runs at `DISPATCH_LEVEL` on hardware thread 2,
/// one at a time. They must not wait, and return quickly: nothing else runs
/// there meanwhile.
pub trait Driver: Send + Sized + 'static {
    const LIMITS: Limits;

    /// What the driver keeps of one device, such as its endpoints.
    ///
    /// The driver gets it as `&mut`, not pinned: whatever the kernel or the
    /// controller has the address of is in the blocks of the driver, to which
    /// an [`Endpoint`](super::Endpoint) or a [`Transfer`] is only a handle. So
    /// a device may be moved, also while its transfers run.
    type Device: 'static;

    /// Makes the driver, as the last step before the registration that may
    /// fail. After a failure the module is unloaded. `module` has the
    /// resources, such as the firmware of a device.
    fn load(module: Module) -> Result<Self, Failure>;

    /// Whether the driver serves this interface. The kernel offers it to
    /// [`add`](Self::add) at once if so, and else asks the next driver. It
    /// also asks for whole devices, without an interface.
    fn supports(
        &mut self,
        device: &DeviceDescriptor,
        interface: Option<&InterfaceDescriptor>,
    ) -> bool;

    /// Accepts the offer, or refuses it by dropping it.
    fn add(&mut self, offer: Offer<'_, Self>);

    /// A transfer has ended. Not called after the removal of the device.
    fn completed(
        &mut self,
        device: &mut Connection<'_, Self>,
        transfer: Transfer<Self>,
        result: Result<(), Failure>,
    );

    /// A timer of the device has expired ([`Timer`](super::Timer)). Not called
    /// after the removal of the device.
    fn expired(&mut self, _device: &mut Connection<'_, Self>, _timer: TimerId) {}
}

/// How a mailbox or an outlet gets to the driver of its device.
///
/// # Safety
///
/// [`with_device`](Self::with_device) uses the storage of this driver.
#[doc(hidden)]
pub unsafe trait DriverStatic: Driver {
    /// Runs `work` with the device of a slot. `false`, and it does not run,
    /// when the device was removed.
    ///
    /// # Safety
    ///
    /// A routine of the driver calls, without a reference to the driver or to
    /// a device. `link` is that of a slot of this driver.
    unsafe fn with_device(
        link: *const Link,
        work: impl FnOnce(&mut Self, &mut Connection<'_, Self>),
    ) -> bool;
}

/// The entries of a driver for the kernel.
#[doc(hidden)]
pub struct Entries {
    pub supports: SupportsDevice,
    pub add: AddDevice,
    pub remove: RemoveDevice,
    pub completed: TransferCompleted,
    pub closed: EndpointClosed,
    pub expired: DeferredRoutine,
}

/// A device's place in the storage of its driver.
#[repr(C)]
struct Slot<
    D: Driver,
    const ENDPOINTS: usize,
    const TRANSFERS: usize,
    const TIMERS: usize,
    const CONTROLS: usize,
> {
    /// First: the blocks and the node have the address of the slot as that of
    /// its link.
    link: Link,
    removing: Cell<bool>,
    device: UnsafeCell<Option<D::Device>>,

    /// The one for requests, if the driver makes any.
    default: [EndpointBlock; CONTROLS],
    endpoints: [EndpointBlock; ENDPOINTS],
    transfers: [TransferBlock; TRANSFERS],
    timers: [TimerBlock; TIMERS],

    _pinned: PhantomPinned,
}

impl<D, const ENDPOINTS: usize, const TRANSFERS: usize, const TIMERS: usize, const CONTROLS: usize>
    Slot<D, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>
where
    D: Driver,
{
    const fn new() -> Self {
        Self {
            link: Link::new(),
            removing: Cell::new(false),
            device: UnsafeCell::new(None),

            default: [const { EndpointBlock::new() }; CONTROLS],
            endpoints: [const { EndpointBlock::new() }; ENDPOINTS],
            transfers: [const { TransferBlock::new() }; TRANSFERS],
            timers: [const { TimerBlock::new() }; TIMERS],

            _pinned: PhantomPinned,
        }
    }

    /// The address that the kernel gets.
    fn link(self: Pin<&'static Self>) -> NonNull<Link> {
        pinned::address(self)
    }

    /// The slot of a device.
    ///
    /// # Safety
    ///
    /// `link` comes from [`Slot::link`] of a slot of this type in a static.
    unsafe fn from_link(link: *const Link) -> Pin<&'static Self> {
        // SAFETY: by the caller; the link is the first field of a slot.
        unsafe { pinned::from_address(link) }
    }

    fn blocks(self: Pin<&'static Self>, node: NonNull<DeviceNode>) -> Blocks {
        Blocks {
            link: self.link(),
            node,
            default: self.default(),
            endpoints: pinned::part(self, |slot| slot.endpoints.as_slice()),
            transfers: pinned::part(self, |slot| slot.transfers.as_slice()),
            timers: pinned::part(self, |slot| slot.timers.as_slice()),
        }
    }

    fn default(self: Pin<&'static Self>) -> Option<Pin<&'static EndpointBlock>> {
        pinned::elements(pinned::part(self, |slot| slot.default.as_slice())).next()
    }

    /// Whether `test` is true for all endpoints, with the default one.
    fn all_endpoints(&self, test: impl Fn(&EndpointBlock) -> bool) -> bool {
        self.default.iter().all(&test) && self.endpoints.iter().all(test)
    }

    /// Whether the kernel has endpoints or close requests of the device.
    fn is_in_kernel(&self) -> bool {
        !self.all_endpoints(|endpoint| !endpoint.is_in_kernel())
    }

    /// Whether nothing is left of an earlier device, also no handle that the
    /// driver kept or forgot.
    fn is_free(&self) -> bool {
        self.link.is_free()
            && self.all_endpoints(EndpointBlock::is_free)
            && self.transfers.iter().all(TransferBlock::is_free)
            && self.timers.iter().all(TimerBlock::is_free)
    }

    fn close_all(self: Pin<&'static Self>) {
        for endpoint in pinned::elements(pinned::part(self, |slot| slot.endpoints.as_slice())) {
            endpoint.close();
        }

        if let Some(endpoint) = self.default() {
            endpoint.close_default();
        }
    }

    /// Gives a removed device back to the kernel once its endpoints are
    /// closed, with which its transfers have ended.
    ///
    /// # Safety
    ///
    /// A routine of the driver calls, without a reference to the device.
    unsafe fn finish_removal(&self) {
        if !self.removing.get() || self.is_in_kernel() {
            return;
        }

        // SAFETY: by the caller, nothing refers to the device.
        unsafe { *self.device.get() = None };
        self.removing.set(false);

        if let Some(node) = self.link.node.take() {
            // SAFETY: the kernel has asked for the node with `RemoveDevice`,
            // and no endpoint, transfer or slot uses it any more.
            unsafe { kernel::UsbdRemoveDeviceComplete(node) };
        }
    }
}

/// The static of a driver, which [`usb::driver!`](super::driver!) defines.
/// The kernel has the address of the driver object and of each block in it.
#[doc(hidden)]
pub struct Storage<
    D: Driver,
    const DEVICES: usize,
    const ENDPOINTS: usize,
    const TRANSFERS: usize,
    const TIMERS: usize,
    const CONTROLS: usize,
> {
    object: UnsafeCell<DriverObject>,
    driver: UnsafeCell<Option<D>>,
    slots: [Slot<D, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>; DEVICES],
    _pinned: PhantomPinned,
}

// SAFETY: before the registration only the loader's thread uses the storage,
// in `prepare`. After it only the routines of the driver do. The kernel runs
// them on hardware thread 2 at `DISPATCH_LEVEL`, where nothing interrupts one
// for another, and no kernel function that they call runs one before it
// returns. The registration hands the driver itself to that thread, which
// `Driver: Send` allows. The device objects are made, used and dropped there.
unsafe impl<
    D,
    const DEVICES: usize,
    const ENDPOINTS: usize,
    const TRANSFERS: usize,
    const TIMERS: usize,
    const CONTROLS: usize,
> Sync for Storage<D, DEVICES, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>
where
    D: Driver,
{
}

impl<
    D,
    const DEVICES: usize,
    const ENDPOINTS: usize,
    const TRANSFERS: usize,
    const TIMERS: usize,
    const CONTROLS: usize,
> Default for Storage<D, DEVICES, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>
where
    D: Driver,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<
    D,
    const DEVICES: usize,
    const ENDPOINTS: usize,
    const TRANSFERS: usize,
    const TIMERS: usize,
    const CONTROLS: usize,
> Storage<D, DEVICES, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>
where
    D: Driver,
{
    pub const fn new() -> Self {
        Self {
            object: UnsafeCell::new(DriverObject::new()),
            driver: UnsafeCell::new(None),
            slots: [const { Slot::new() }; DEVICES],
            _pinned: PhantomPinned,
        }
    }

    /// Makes everything ready for the registration.
    ///
    /// # Safety
    ///
    /// The loader's thread calls it once, before anything else uses the
    /// storage. The entries run the functions of this storage.
    pub unsafe fn prepare(
        &'static self,
        module: Module,
        entries: &Entries,
    ) -> Result<PreparedDriver<D>, Failure> {
        let size = const {
            assert!(
                ENDPOINTS != 0 || D::LIMITS.control,
                "a driver needs endpoints or requests"
            );
            assert!(
                D::LIMITS.transfer_size <= u32::MAX as usize,
                "the kernel counts bytes in 32 bits"
            );
            let size = DEVICES * TRANSFERS * D::LIMITS.transfer_size;
            assert!(
                size <= isize::MAX as usize,
                "the buffers of the driver do not fit in memory"
            );
            NonZeroUsize::new(size).expect("a driver needs devices, transfers and a transfer size")
        };
        let memory = PhysicalMemory::allocate(size).ok_or(Failure::INSUFFICIENT_RESOURCES)?;

        let storage = pinned::storage(self);
        let slots = pinned::part(storage, |storage| storage.slots.as_slice());

        for (index, slot) in pinned::elements(slots).enumerate() {
            let link = slot.link();
            for endpoint in slot.default.iter().chain(&slot.endpoints) {
                endpoint.prepare(link, entries.closed);
            }

            for (transfer_index, transfer) in slot.transfers.iter().enumerate() {
                let offset = (index * TRANSFERS + transfer_index) * D::LIMITS.transfer_size;
                // SAFETY: the memory has room for the buffers of all slots.
                let buffer = unsafe { memory.base().add(offset) };
                transfer.prepare(buffer, D::LIMITS.transfer_size as u32, entries.completed);
            }
            for (timer_index, timer) in slot.timers.iter().enumerate() {
                timer.prepare(link, timer_index, entries.expired);
            }
        }

        // SAFETY: by the caller, nothing else refers to the object.
        let object = unsafe { &mut *self.object.get() };
        object.supports_device = Some(entries.supports);
        object.add_device = Some(entries.add);
        object.remove_device = Some(entries.remove);

        // SAFETY: by the caller, nothing else refers to the driver.
        unsafe { *self.driver.get() = Some(D::load(module)?) };

        Ok(PreparedDriver {
            object: pinned::address(pinned::part(storage, |storage| &storage.object)),
            driver: &self.driver,
            memory,
        })
    }

    /// The driver. `None` only before the registration.
    ///
    /// # Safety
    ///
    /// A routine of the driver calls, and no other reference to the driver
    /// exists.
    #[allow(clippy::mut_from_ref)]
    unsafe fn driver(&self) -> Option<&mut D> {
        // SAFETY: by the caller.
        unsafe { (*self.driver.get()).as_mut() }
    }

    fn free_slot(
        &'static self,
    ) -> Option<Pin<&'static Slot<D, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>>> {
        let slots = pinned::part(pinned::storage(self), |storage| storage.slots.as_slice());

        pinned::elements(slots).find(|slot| slot.is_free())
    }

    /// `SupportsDevice` of the driver object.
    ///
    /// # Safety
    ///
    /// The kernel calls. So the descriptors are valid for the call, and no
    /// other routine of the driver runs.
    pub unsafe fn supports(
        &'static self,
        interface: Option<NonNull<InterfaceDescriptor>>,
        device: NonNull<DeviceDescriptor>,
    ) -> Boolean {
        // An interface that is claimed cannot go to another driver any more.
        if self.free_slot().is_none() {
            return Boolean::from(false);
        }

        // SAFETY: this is the only reference to the driver.
        let Some(driver) = (unsafe { self.driver() }) else {
            return Boolean::from(false);
        };
        // SAFETY: by the caller.
        let (device, interface) = unsafe {
            (
                device.as_ref(),
                interface.map(|interface| interface.as_ref()),
            )
        };

        Boolean::from(driver.supports(device, interface))
    }

    /// `AddDevice` of the driver object.
    ///
    /// # Safety
    ///
    /// The kernel calls, with a node that waits for the answer. It calls no
    /// other routine of the driver before this one returns, also not from the
    /// functions that the driver calls here: it ends transfers and closes in
    /// the routine of the controller's interrupt, which starts after this one.
    pub unsafe fn add(&'static self, node: NonNull<DeviceNode>) {
        let mut status = Failure::UNSUCCESSFUL.status();

        // SAFETY: this is the only reference to the driver.
        if let (Some(slot), Some(driver)) = (self.free_slot(), unsafe { self.driver() }) {
            // SAFETY: the field is the driver's until the device is removed.
            unsafe { (*node.as_ptr()).extension = slot.link().as_ptr() };
            slot.link.node.set(Some(node));

            driver.add(Offer {
                blocks: slot.blocks(node),
                // SAFETY: a free slot has no other reference to its device.
                device: unsafe { &mut *slot.get_ref().device.get() },
            });

            // SAFETY: the reference of the offer has ended.
            let accepted = unsafe { (*slot.device.get()).is_some() };
            if !accepted {
                slot.close_all();
            }
            // The kernel may free a refused node at once. So one that a close
            // still needs is accepted, and served by nobody.
            if accepted || slot.is_in_kernel() {
                status = NtStatus::SUCCESS;
            } else {
                slot.link.node.set(None);
            }
        }

        // SAFETY: the kernel waits for this answer, and gets it only here.
        unsafe { kernel::UsbdAddDeviceComplete(node, status) };
    }

    /// `RemoveDevice` of the driver object.
    ///
    /// # Safety
    ///
    /// The kernel calls, with a node that it got a success for. It may call
    /// twice before it has the node back.
    pub unsafe fn remove(node: NonNull<DeviceNode>) {
        // SAFETY: `add` stored the link of a slot of this storage.
        let slot = unsafe {
            Slot::<D, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>::from_link((*node.as_ptr()).extension)
        };

        slot.removing.set(true);
        slot.close_all();
        // SAFETY: this routine has no reference to the device.
        unsafe { slot.finish_removal() };
    }

    /// The completion routine of all transfers.
    ///
    /// # Safety
    ///
    /// The kernel calls, with a transfer of this storage, which it gives back.
    /// As for [`Storage::add`], no other routine of the driver runs before
    /// this one returns.
    pub unsafe fn completed(&'static self, transfer: NonNull<AsyncTransfer>, status: NtStatus) {
        // SAFETY: the kernel has the transfer from a block of this storage,
        // whose link is that of a slot.
        let (slot, block) = unsafe {
            (
                Slot::<D, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>::from_link(
                    (*transfer.as_ptr()).context,
                ),
                TransferBlock::from_raw(transfer),
            )
        };
        block.ended();
        let transfer = Transfer::new(block);

        // The transfers of a removed device and of a refused one end here.
        // SAFETY: by the caller; nothing here refers to the device.
        if let Some((driver, mut device)) = unsafe { self.served(slot) } {
            driver.completed(&mut device, transfer, Failure::check(status));
        }
    }

    /// The driver and the device of a slot, unless it was removed or refused.
    ///
    /// # Safety
    ///
    /// A routine of the driver calls, without a reference to either.
    #[allow(clippy::mut_from_ref)]
    unsafe fn served<'a>(
        &'a self,
        slot: Pin<&'static Slot<D, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>>,
    ) -> Option<(&'a mut D, Connection<'a, D>)> {
        let node = slot.link.node.get().filter(|_| !slot.removing.get())?;
        // SAFETY: by the caller, these are the only references.
        let (device, driver) =
            unsafe { ((*slot.get_ref().device.get()).as_mut()?, self.driver()?) };

        Some((
            driver,
            Connection {
                blocks: slot.blocks(node),
                device,
            },
        ))
    }

    /// [`DriverStatic::with_device`], with its contract.
    ///
    /// # Safety
    ///
    /// As there.
    pub unsafe fn with_device(
        &'static self,
        link: *const Link,
        work: impl FnOnce(&mut D, &mut Connection<'_, D>),
    ) -> bool {
        // SAFETY: by the caller.
        let served = unsafe {
            let slot = Slot::<D, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>::from_link(link);

            self.served(slot)
        };
        let Some((driver, mut device)) = served else {
            return false;
        };
        work(driver, &mut device);

        true
    }

    /// The routine of all timers.
    ///
    /// # Safety
    ///
    /// The kernel calls, for a timer of this storage, on the hardware thread
    /// of the other routines. So none of them runs before this one returns.
    pub unsafe fn expired(&'static self, call: NonNull<Kdpc>) {
        // The entry is there for each driver, but nothing calls it.
        if const { TIMERS == 0 } {
            return;
        }

        // SAFETY: the kernel has the address from a block of this storage,
        // whose link is that of a slot.
        let (slot, block) = unsafe {
            let block = TimerBlock::from_call(call);

            (
                Slot::<D, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>::from_link(block.link()),
                block,
            )
        };
        if !block.has_expired() {
            return;
        }

        // SAFETY: by the caller; nothing here refers to the device.
        if let Some((driver, mut device)) = unsafe { self.served(slot) } {
            driver.expired(&mut device, block.id());
        }
    }

    /// The completion routine of all close requests.
    ///
    /// # Safety
    ///
    /// The kernel calls, with a request of this storage, which it gives back.
    pub unsafe fn closed(request: NonNull<AsyncRequest>) {
        // SAFETY: as in `completed`.
        let slot = unsafe {
            let block = EndpointBlock::from_request(request);
            block.closed();

            Slot::<D, ENDPOINTS, TRANSFERS, TIMERS, CONTROLS>::from_link(block.link())
        };

        // SAFETY: this routine has no reference to the device.
        unsafe { slot.finish_removal() };
    }
}

/// A driver that only has to be registered.
#[doc(hidden)]
pub struct PreparedDriver<D: Driver> {
    object: NonNull<DriverObject>,
    driver: &'static UnsafeCell<Option<D>>,
    memory: PhysicalMemory,
}

impl<D> Prepared for PreparedDriver<D>
where
    D: Driver,
{
    fn register(self) {
        self.memory.leak();

        // SAFETY: the object is part of a static, and so is all that its
        // entries use.
        unsafe { kernel::UsbdRegisterDriverObject(self.object) };
    }

    fn discard(self) {
        // SAFETY: the driver was not registered, so nothing else refers to
        // it. The memory is freed with `self`.
        unsafe { *self.driver.get() = None };
    }
}

/// Defines the static and the entries of a [`Driver`] for the kernel. Import
/// it as `usb::driver!`.
#[macro_export]
macro_rules! usb_driver {
    ($driver:ty) => {
        const _: () = {
            use ::core::ptr::NonNull;

            use $crate::sys::status::NtStatus;
            use $crate::sys::xboxkrnl::Boolean;
            use $crate::sys::xboxkrnl::Kdpc;
            use $crate::usb::DeviceDescriptor;
            use $crate::usb::InterfaceDescriptor;
            use $crate::usb::raw;

            const LIMITS: $crate::usb::Limits = <$driver as $crate::usb::Driver>::LIMITS;

            type Storage = $crate::usb::Storage<
                $driver,
                { LIMITS.devices },
                { LIMITS.endpoints },
                { LIMITS.transfers },
                { LIMITS.timers },
                { LIMITS.control as usize },
            >;

            static STORAGE: Storage = Storage::new();

            // SAFETY of the entries: only the kernel has them, from the driver
            // object and the blocks of this storage.
            unsafe extern "C" fn supports(
                interface: Option<NonNull<InterfaceDescriptor>>,
                device: NonNull<DeviceDescriptor>,
                _object: *mut raw::DriverObject,
            ) -> Boolean {
                unsafe { STORAGE.supports(interface, device) }
            }

            unsafe extern "C" fn add(node: NonNull<raw::DeviceNode>) {
                unsafe { STORAGE.add(node) }
            }

            unsafe extern "C" fn remove(node: NonNull<raw::DeviceNode>) {
                unsafe { Storage::remove(node) }
            }

            unsafe extern "C" fn completed(
                transfer: NonNull<raw::AsyncTransfer>,
                status: NtStatus,
            ) {
                unsafe { STORAGE.completed(transfer, status) }
            }

            unsafe extern "C" fn closed(request: NonNull<raw::AsyncRequest>, _status: NtStatus) {
                unsafe { Storage::closed(request) }
            }

            unsafe extern "C" fn expired(
                call: NonNull<Kdpc>,
                _context: *mut ::core::ffi::c_void,
                _argument1: u32,
                _argument2: u32,
            ) {
                unsafe { STORAGE.expired(call) }
            }

            // SAFETY: this is the storage, and the function has the contract
            // of that of the storage.
            unsafe impl $crate::usb::DriverStatic for $driver {
                unsafe fn with_device(
                    link: *const $crate::usb::Link,
                    work: impl FnOnce(&mut Self, &mut $crate::usb::Connection<'_, Self>),
                ) -> bool {
                    unsafe { STORAGE.with_device(link, work) }
                }
            }

            // SAFETY: `prepare` has the contract of `Storage::prepare`.
            unsafe impl $crate::module::Component for $driver {
                type Prepared = $crate::usb::PreparedDriver<$driver>;

                unsafe fn prepare(
                    module: $crate::module::Module,
                ) -> Result<Self::Prepared, $crate::Failure> {
                    let entries = $crate::usb::Entries {
                        supports: $crate::__entry!(raw::SupportsDevice, supports),
                        add: $crate::__entry!(raw::AddDevice, add),
                        remove: $crate::__entry!(raw::RemoveDevice, remove),
                        completed: $crate::__entry!(raw::TransferCompleted, completed),
                        closed: $crate::__entry!(raw::EndpointClosed, closed),
                        expired: $crate::__entry!(raw::DeferredRoutine, expired),
                    };

                    unsafe { STORAGE.prepare(module, &entries) }
                }
            }
        };
    };
}
