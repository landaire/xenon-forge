use core::num::NonZeroUsize;
use core::ptr::NonNull;

use xbox360_sys::xboxkrnl::MemoryRegion;
use xbox360_sys::xboxkrnl::PageProtection;

use crate::kernel;

/// Physical memory of the system region, which a device can read and write
/// and the pages of a module are not. It is freed on drop.
///
/// The pages are cached, and the caches of the processor see what a device
/// writes: the kernel's own drivers use such memory without a flush. So a
/// buffer needs no volatile access, only the certainty that the device is
/// done with it, which the kernel's completion routine gives.
#[derive(Debug)]
pub struct PhysicalMemory {
    base: NonNull<u8>,
}

// SAFETY: the value is the only owner of the memory, which belongs to no
// thread.
unsafe impl Send for PhysicalMemory {}
// SAFETY: a shared one gives only the address.
unsafe impl Sync for PhysicalMemory {}

impl PhysicalMemory {
    /// Whole pages of 4 KiB. `None` when there is no memory left.
    ///
    /// Call it below `DISPATCH_LEVEL`.
    pub fn allocate(length: NonZeroUsize) -> Option<Self> {
        // The kernel rounds a length near `usize::MAX` up to 0 pages, and
        // gives an address without memory.
        if length.get() > isize::MAX as usize {
            return None;
        }

        // SAFETY: the call takes no address, and the region and the
        // protection are valid.
        let base = unsafe {
            kernel::MmAllocatePhysicalMemory(
                MemoryRegion::System as u32,
                length.get(),
                PageProtection::READWRITE,
            )
        };

        Some(Self {
            base: NonNull::new(base)?,
        })
    }

    /// The first byte. What the memory holds is not known.
    pub fn base(&self) -> NonNull<u8> {
        self.base
    }

    /// Keeps the memory until the console is turned off.
    pub fn leak(self) {
        core::mem::forget(self);
    }
}

impl Drop for PhysicalMemory {
    fn drop(&mut self) {
        // SAFETY: `allocate` got the memory from this region, and its owner
        // ends here.
        unsafe { kernel::MmFreePhysicalMemory(MemoryRegion::System as u32, self.base.as_ptr()) };
    }
}
