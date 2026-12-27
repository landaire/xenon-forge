//! The structures that the kernel shares with a driver, as
//! `<xbox360/xboxkrnl/usbd.h>` declares them.

use core::ffi::c_void;
use core::marker::PhantomData;
use core::marker::PhantomPinned;
use core::ptr::NonNull;

use xbox360_sys::status::NtStatus;
use xbox360_sys::xboxkrnl::Boolean;
use xbox360_sys::xboxkrnl::Kdpc;

use super::block::Link;
use super::code::LittleEndian16;
use super::descriptor::DeviceDescriptor;
use super::descriptor::InterfaceDescriptor;

/// `USBD_DEVICE_NODE`. The kernel owns it; `extension` is the driver's from
/// `AddDevice` until `UsbdRemoveDeviceComplete`.
#[repr(C)]
pub struct DeviceNode {
    pub extension: *const Link,
    _reserved: [u32; 3],
}

/// An open endpoint of the kernel.
#[repr(C)]
pub struct KernelEndpoint {
    _opaque: [u8; 0],
}

pub type EndpointHandle = NonNull<KernelEndpoint>;

/// `USBD_ASYNC_REQUEST`: the request to close an endpoint.
#[repr(C)]
pub struct AsyncRequest {
    pub context: *const Link,
    pub routine: Option<EndpointClosed>,
    pub endpoint: Option<EndpointHandle>,
    /// The kernel's while it has the request.
    _reserved: [usize; 2],
}

/// `USBD_ASYNC_TRANSFER`.
#[repr(C)]
pub struct AsyncTransfer {
    pub context: *const Link,
    pub routine: Option<TransferCompleted>,
    pub endpoint: Option<EndpointHandle>,
    /// The kernel's while it has the transfer.
    _reserved_0c: *mut c_void,
    /// Less data than `length` is no error.
    pub allow_short: bool,
    _reserved_11: [u8; 3],
    pub buffer: Option<NonNull<u8>>,
    pub length: u32,
    pub completed: u32,
}

/// `USB_CONTROL_SETUP_PACKET`, as it goes to the device.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupPacket {
    pub request_type: u8,
    pub request: u8,
    pub value: LittleEndian16,
    pub index: LittleEndian16,
    pub length: LittleEndian16,
}

/// `USBD_CONTROL_TRANSFER`.
#[repr(C)]
pub struct ControlTransfer {
    pub transfer: AsyncTransfer,
    pub setup: SetupPacket,
}

/// `USB_ENDPOINT_DESCRIPTOR`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawEndpointDescriptor {
    pub length: u8,
    pub descriptor_type: u8,
    pub address: u8,
    pub attributes: u8,
    pub max_packet_size: LittleEndian16,
    pub interval: u8,
}

pub type SupportsDevice = unsafe extern "C" fn(
    Option<NonNull<InterfaceDescriptor>>,
    NonNull<DeviceDescriptor>,
    *mut DriverObject,
) -> Boolean;
pub type AddDevice = unsafe extern "C" fn(NonNull<DeviceNode>);
pub type RemoveDevice = unsafe extern "C" fn(NonNull<DeviceNode>);
pub type TransferCompleted = unsafe extern "C" fn(NonNull<AsyncTransfer>, NtStatus);
pub type EndpointClosed = unsafe extern "C" fn(NonNull<AsyncRequest>, NtStatus);
/// `KDEFERRED_ROUTINE`, with its call, the context and two arguments.
pub type DeferredRoutine = unsafe extern "C" fn(NonNull<Kdpc>, *mut c_void, u32, u32);

/// `USBD_DRIVER_OBJECT`.
#[repr(C)]
pub struct DriverObject {
    /// The kernel's list of drivers. Null before the registration.
    _links: [*mut c_void; 2],
    _characteristics: u32,
    pub add_device: Option<AddDevice>,
    pub remove_device: Option<RemoveDevice>,
    pub supports_device: Option<SupportsDevice>,
    _event_notify: Option<unsafe extern "C" fn()>,
    /// The kernel's list goes through the object.
    _pinned: PhantomData<PhantomPinned>,
}

impl AsyncRequest {
    pub(super) const fn new() -> Self {
        Self {
            context: core::ptr::null(),
            routine: None,
            endpoint: None,
            _reserved: [0; 2],
        }
    }
}

impl ControlTransfer {
    pub(super) const fn new() -> Self {
        Self {
            transfer: AsyncTransfer {
                context: core::ptr::null(),
                routine: None,
                endpoint: None,
                _reserved_0c: core::ptr::null_mut(),
                allow_short: false,
                _reserved_11: [0; 3],
                buffer: None,
                length: 0,
                completed: 0,
            },
            setup: SetupPacket {
                request_type: 0,
                request: 0,
                value: LittleEndian16::new(0),
                index: LittleEndian16::new(0),
                length: LittleEndian16::new(0),
            },
        }
    }
}

impl DriverObject {
    pub(super) const fn new() -> Self {
        Self {
            _links: [core::ptr::null_mut(); 2],
            _characteristics: 0,
            add_device: None,
            remove_device: None,
            supports_device: None,
            _event_notify: None,
            _pinned: PhantomData,
        }
    }
}

const _: () = {
    use core::mem::offset_of;

    assert!(size_of::<SetupPacket>() == 8);
    assert!(size_of::<RawEndpointDescriptor>() == 7);

    // The console's pointers have 32 bits.
    if size_of::<usize>() == 4 {
        assert!(size_of::<DeviceNode>() == 0x10);
        assert!(size_of::<AsyncRequest>() == 0x14);
        assert!(offset_of!(AsyncTransfer, allow_short) == 0x10);
        assert!(offset_of!(AsyncTransfer, buffer) == 0x14);
        assert!(size_of::<AsyncTransfer>() == 0x20);
        assert!(offset_of!(ControlTransfer, setup) == 0x20);
        assert!(offset_of!(DriverObject, add_device) == 0x0c);
        assert!(offset_of!(DriverObject, remove_device) == 0x10);
        assert!(offset_of!(DriverObject, supports_device) == 0x14);
        assert!(size_of::<DriverObject>() == 0x1c);
    }
};
