//! The kernel functions that drivers use. On the console they are the
//! imports, checked against their C declarations. Elsewhere the program that
//! uses this crate defines them, as `tests/simulation` does.

#![allow(non_snake_case)]

use core::ffi::c_void;
use core::ptr::NonNull;
use core::time::Duration;

use xbox360_sys::status::NtStatus;
use xbox360_sys::xboxkrnl::Boolean;
use xbox360_sys::xboxkrnl::Boolean8;
use xbox360_sys::xboxkrnl::Handle;
use xbox360_sys::xboxkrnl::Irql;
use xbox360_sys::xboxkrnl::Kdpc;
use xbox360_sys::xboxkrnl::KspinLock;
use xbox360_sys::xboxkrnl::Ktimer;
use xbox360_sys::xboxkrnl::PageProtection;
use xbox360_sys::xboxkrnl::PoolTag;
use xbox360_sys::xboxkrnl::PoolType;
use xbox360_sys::xboxkrnl::ProcessType;
use xbox360_sys::xboxkrnl::RtlCriticalSection;
use xbox360_sys::xboxkrnl::ThreadCreationFlags;
use xbox360_sys::xboxkrnl::TimerType;

use crate::thread::StartRoutine;
use crate::usb::descriptor::DeviceDescriptor;
use crate::usb::raw::AsyncRequest;
use crate::usb::raw::AsyncTransfer;
use crate::usb::raw::DeferredRoutine;
use crate::usb::raw::DeviceNode;
use crate::usb::raw::DriverObject;
use crate::usb::raw::EndpointHandle;
use crate::usb::raw::RawEndpointDescriptor;

macro_rules! functions {
    ($(fn $name:ident($($argument:ident: $type:ty),* $(,)?) -> $result:ty;)*) => {
        $(
            xbox360_sys::declare_import!(
                ffi = ::xbox360_sys::ffi,
                pub(crate) $name($($argument: $type),*) -> $result
            );
        )*

        #[cfg(not(any(target_os = "xbox360", xbox360_docs)))]
        unsafe extern "C" {
            $(pub(crate) fn $name($($argument: $type),*) -> $result;)*
        }
    };
}

functions! {
    fn MmAllocatePhysicalMemory(region: u32, length: usize, protect: PageProtection) -> *mut u8;
    fn MmFreePhysicalMemory(region: u32, base: *mut u8) -> ();

    fn ExAllocatePoolTypeWithTag(length: usize, tag: PoolTag, pool: PoolType) -> *mut u8;
    fn ExFreePool(memory: *mut u8) -> ();

    fn KeEnterCriticalRegion() -> ();
    fn KeLeaveCriticalRegion() -> ();
    fn RtlInitializeCriticalSection(section: *mut RtlCriticalSection) -> ();
    fn RtlEnterCriticalSection(section: *mut RtlCriticalSection) -> ();
    fn RtlLeaveCriticalSection(section: *mut RtlCriticalSection) -> ();

    fn ExCreateThread(
        thread: *mut Handle,
        stack_size: usize,
        id: *mut Handle,
        system_routine: Option<unsafe extern "C" fn()>,
        start: StartRoutine,
        context: *mut c_void,
        flags: ThreadCreationFlags,
    ) -> NtStatus;
    fn NtClose(handle: Handle) -> NtStatus;

    fn XexGetModuleSection(
        module: u32,
        name: *const u8,
        address: *mut *const u8,
        length: *mut u32,
    ) -> NtStatus;

    fn KeQueryInterruptTime() -> u64;
    fn KeInitializeDpc(call: *mut Kdpc, routine: DeferredRoutine, context: *mut c_void) -> ();
    fn KeInitializeTimerEx(timer: *mut Ktimer, kind: TimerType, process: ProcessType) -> ();
    fn KeInsertQueueDpc(call: *mut Kdpc, argument1: u32, argument2: u32) -> Boolean;
    fn KfAcquireSpinLock(lock: *mut KspinLock) -> Irql;
    fn KfReleaseSpinLock(lock: *mut KspinLock, level: Irql) -> ();
    fn KeSetTimerEx(timer: *mut Ktimer, due_time: i64, period: u32, call: *mut Kdpc) -> Boolean8;
    fn KeCancelTimer(timer: *mut Ktimer) -> Boolean8;

    fn UsbdRegisterDriverObject(driver: NonNull<DriverObject>) -> ();
    fn UsbdAddDeviceComplete(device: NonNull<DeviceNode>, status: NtStatus) -> ();
    fn UsbdRemoveDeviceComplete(device: NonNull<DeviceNode>) -> ();

    fn UsbdGetDeviceDescriptor(device: NonNull<DeviceNode>) -> NonNull<DeviceDescriptor>;
    fn UsbdGetEndpointDescriptor(
        device: NonNull<DeviceNode>,
        index: u32,
        transfer_type: u32,
        direction: u32,
    ) -> Option<NonNull<RawEndpointDescriptor>>;

    fn UsbdOpenDefaultEndpoint(
        device: NonNull<DeviceNode>,
        endpoint: *mut Option<EndpointHandle>,
    ) -> NtStatus;
    fn UsbdOpenEndpoint(
        device: NonNull<DeviceNode>,
        transfer_type: u32,
        address: u32,
        packet_size: u32,
        interval: u32,
        endpoint: *mut Option<EndpointHandle>,
    ) -> NtStatus;
    fn UsbdResetEndpoint(device: NonNull<DeviceNode>, endpoint: EndpointHandle) -> ();
    fn UsbdQueueCloseDefaultEndpoint(
        device: NonNull<DeviceNode>,
        request: NonNull<AsyncRequest>,
    ) -> ();
    fn UsbdQueueCloseEndpoint(device: NonNull<DeviceNode>, request: NonNull<AsyncRequest>) -> ();

    fn UsbdQueueAsyncTransfer(device: NonNull<DeviceNode>, transfer: NonNull<AsyncTransfer>) -> ();
}

/// `time` in the kernel's units of 100 ns, up to the most that it can count.
/// A part of a unit counts as one, so that nothing ends too early.
pub(crate) const fn time_units(time: Duration) -> i64 {
    const PER_SECOND: u64 = 10_000_000;

    // Without `as_nanos`, whose 128 bits need a large division.
    let units = time
        .as_secs()
        .saturating_mul(PER_SECOND)
        .saturating_add(time.subsec_nanos().div_ceil(100) as u64);

    if units > i64::MAX as u64 {
        i64::MAX
    } else {
        units as i64
    }
}

#[cfg(not(any(target_os = "xbox360", xbox360_docs)))]
unsafe extern "C" {
    /// `DbgPrint` with its arguments in an array: Rust programs cannot define
    /// a function with a variable number of them.
    pub(crate) fn SimulationPrint(format: *const u8, arguments: *const u32, count: usize);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_in_units_of_the_kernel() {
        assert_eq!(time_units(Duration::ZERO), 0);
        assert_eq!(time_units(Duration::from_nanos(1)), 1);
        assert_eq!(time_units(Duration::from_nanos(200)), 2);
        assert_eq!(time_units(Duration::from_nanos(201)), 3);
        assert_eq!(time_units(Duration::from_millis(1500)), 15_000_000);
        assert_eq!(time_units(Duration::MAX), i64::MAX);
    }
}
