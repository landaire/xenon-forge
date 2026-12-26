use core::fmt;
use core::marker::PhantomData;
use core::ops::Deref;
use core::ops::DerefMut;
use core::ptr::NonNull;

use xbox360_sys::xboxkrnl::PoolTag;
use xbox360_sys::xboxkrnl::PoolType;

use crate::Failure;
use crate::kernel;

/// A value in the kernel's pool for the system, which stays when a title ends.
/// It is dropped and its memory freed with the box.
///
/// Use it below `DISPATCH_LEVEL`.
pub struct PoolBox<T>
where
    T: ?Sized,
{
    value: NonNull<T>,

    _owns: PhantomData<T>,
}

// SAFETY: the box is the only owner of the value.
unsafe impl<T> Send for PoolBox<T> where T: Send + ?Sized {}
// SAFETY: a shared box gives only shared references to the value.
unsafe impl<T> Sync for PoolBox<T> where T: Sync + ?Sized {}

impl<T> PoolBox<T> {
    /// `INSUFFICIENT_RESOURCES` when there is no memory left. The value is
    /// dropped then.
    pub fn new(value: T) -> Result<Self, Failure> {
        const {
            assert!(
                align_of::<T>() <= 8,
                "memory of the pool is aligned to 8 bytes"
            );
        }
        let memory = allocate(size_of::<T>())?.cast::<T>();

        // SAFETY: the memory is new, large enough and aligned.
        unsafe { memory.write(value) };

        Ok(Self {
            value: memory,
            _owns: PhantomData,
        })
    }
}

impl PoolBox<[u8]> {
    /// Memory of `length` bytes, all 0. They are never on the stack, which is
    /// small.
    ///
    /// `INSUFFICIENT_RESOURCES` when there is not as much left.
    pub fn zeroed(length: usize) -> Result<Self, Failure> {
        let memory = allocate(length)?;

        // SAFETY: the memory is new and has this length.
        unsafe { memory.write_bytes(0, length) };

        Ok(Self {
            value: NonNull::slice_from_raw_parts(memory, length),
            _owns: PhantomData,
        })
    }
}

fn allocate(size: usize) -> Result<NonNull<u8>, Failure> {
    const TAG: PoolTag = PoolTag::new(*b"Drvr");

    // No value in Rust is larger. The kernel rounds a size near `usize::MAX`
    // up to 0 pages, and gives an address without memory.
    if size > isize::MAX as usize {
        return Err(Failure::INSUFFICIENT_RESOURCES);
    }

    // SAFETY: the call takes no address.
    let memory = unsafe { kernel::ExAllocatePoolTypeWithTag(size.max(1), TAG, PoolType::System) };

    NonNull::new(memory).ok_or(Failure::INSUFFICIENT_RESOURCES)
}

impl<T> PoolBox<T>
where
    T: ?Sized,
{
    /// The address of the value, for the kernel to keep.
    /// [`from_raw`](Self::from_raw) makes the box again.
    pub fn into_raw(self) -> NonNull<T> {
        let value = self.value;
        core::mem::forget(self);

        value
    }

    /// # Safety
    ///
    /// `value` comes from [`into_raw`](Self::into_raw), and nothing uses it
    /// but the new box.
    pub unsafe fn from_raw(value: NonNull<T>) -> Self {
        Self {
            value,
            _owns: PhantomData,
        }
    }
}

impl<T> Deref for PoolBox<T>
where
    T: ?Sized,
{
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: the box owns the value, which `new` wrote.
        unsafe { self.value.as_ref() }
    }
}

impl<T> DerefMut for PoolBox<T>
where
    T: ?Sized,
{
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: as above, and the box is borrowed exclusively.
        unsafe { self.value.as_mut() }
    }
}

impl<T> Drop for PoolBox<T>
where
    T: ?Sized,
{
    fn drop(&mut self) {
        // SAFETY: the box owns the value and its memory, and both end here.
        unsafe {
            self.value.drop_in_place();
            kernel::ExFreePool(self.value.as_ptr().cast());
        }
    }
}

impl<T> fmt::Debug for PoolBox<T>
where
    T: fmt::Debug + ?Sized,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        T::fmt(self, f)
    }
}
