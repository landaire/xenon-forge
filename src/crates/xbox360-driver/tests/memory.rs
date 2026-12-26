//! Memory that the kernel cannot give, and a resource without bytes.

use std::num::NonZeroUsize;

use xbox360_driver::Failure;
use xbox360_driver::PhysicalMemory;
use xbox360_driver::PoolBox;
use xbox360_driver::module::Component;
use xbox360_driver::module::Module;
use xbox360_driver::sys::status::NtStatus;
use xbox360_driver::sys::xboxkrnl::PageProtection;
use xbox360_driver::sys::xboxkrnl::PoolTag;
use xbox360_driver::sys::xboxkrnl::PoolType;

const ATTACH: u32 = 1;
const MODULE: u32 = 7;

struct Empty;

// SAFETY: there is no contract to keep.
unsafe impl Component for Empty {
    type Prepared = ();

    unsafe fn prepare(module: Module) -> Result<(), Failure> {
        assert_eq!(module.section(c"empty")?, []);

        Ok(())
    }
}

xbox360_driver::module!(Empty);

/// The kernel gives no address for a resource without bytes.
#[unsafe(no_mangle)]
extern "C" fn XexGetModuleSection(
    module: u32,
    _name: *const u8,
    address: &mut *const u8,
    length: &mut u32,
) -> NtStatus {
    assert_eq!(module, MODULE);
    (*address, *length) = (std::ptr::null(), 0);

    NtStatus::SUCCESS
}

/// For a length near the end of the address space the kernel counts 0 pages
/// and gives an address without memory. There is none for the others.
#[unsafe(no_mangle)]
extern "C" fn ExAllocatePoolTypeWithTag(length: usize, _tag: PoolTag, _pool: PoolType) -> *mut u8 {
    let address = if length > isize::MAX as usize { 8 } else { 0 };

    std::ptr::without_provenance_mut(address)
}

#[unsafe(no_mangle)]
extern "C" fn ExFreePool(_memory: *mut u8) {
    panic!("there is nothing to free");
}

#[unsafe(no_mangle)]
extern "C" fn MmAllocatePhysicalMemory(
    _region: u32,
    length: usize,
    _protect: PageProtection,
) -> *mut u8 {
    let address = if length > isize::MAX as usize {
        0x1000
    } else {
        0
    };

    std::ptr::without_provenance_mut(address)
}

#[unsafe(no_mangle)]
extern "C" fn MmFreePhysicalMemory(_region: u32, _base: *mut u8) {
    panic!("there is nothing to free");
}

#[test]
fn a_resource_without_bytes() {
    // SAFETY: the test is the loader.
    assert!(unsafe { __driver_module_enter(MODULE, ATTACH, 0) }.get());
}

#[test]
fn more_memory_than_a_value_can_have() {
    for length in [isize::MAX as usize, isize::MAX as usize + 1, usize::MAX] {
        assert_eq!(
            PoolBox::<[u8]>::zeroed(length).err(),
            Some(Failure::INSUFFICIENT_RESOURCES)
        );
        assert!(PhysicalMemory::allocate(NonZeroUsize::new(length).unwrap()).is_none());
    }
}
