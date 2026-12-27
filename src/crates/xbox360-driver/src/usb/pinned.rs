//! The only place that makes pins.
//!
//! The kernel and the controller have the addresses of parts of a driver's
//! static storage. A `Pin<&'static T>` is such a part: it is `!Unpin`, stays
//! where it is for ever, and may give its address away. Pins start at the
//! storage, go down to its parts, and come back from the kernel as the
//! address that it was given.

use core::pin::Pin;
use core::ptr::NonNull;

use super::block::EndpointBlock;
use super::block::Link;
use super::block::TransferBlock;
use super::raw::DriverObject;
use super::timer::TimerBlock;

/// Does not compile for a type that is `Unpin`: `check` is ambiguous then.
macro_rules! assert_not_unpin {
    ($($type:ty),+ $(,)?) => {
        const _: () = {
            trait IsUnpin<T> {
                fn check() {}
            }

            impl<T> IsUnpin<()> for T {}
            impl<T> IsUnpin<u8> for T where T: Unpin {}

            $(let _ = <$type as IsUnpin<_>>::check;)+
        };
    };
}

// The kernel or the controller has the address of each.
assert_not_unpin!(DriverObject, Link, EndpointBlock, TransferBlock, TimerBlock);

/// The storage of a driver.
pub(super) fn storage<T>(storage: &'static T) -> Pin<&'static T> {
    Pin::static_ref(storage)
}

/// A part of `whole`. `select` works for every lifetime, so it can only
/// return what it gets a reference to, or something else that is static.
pub(super) fn part<T, U>(whole: Pin<&'static T>, select: impl FnOnce(&T) -> &U) -> Pin<&'static U>
where
    T: ?Sized,
    U: ?Sized,
{
    Pin::static_ref(select(whole.get_ref()))
}

/// The elements of `whole`, one after the other.
pub(super) fn elements<T>(whole: Pin<&'static [T]>) -> impl Iterator<Item = Pin<&'static T>> {
    whole.get_ref().iter().map(Pin::static_ref)
}

/// The address of `whole` as that of its first field, which the kernel gets.
/// It is valid for the whole of it.
pub(super) fn address<T, First>(whole: Pin<&'static T>) -> NonNull<First> {
    NonNull::from(whole.get_ref()).cast()
}

/// What the kernel gives back by the address of its first field.
///
/// # Safety
///
/// `first` comes from [`address`] of a `T`.
pub(super) unsafe fn from_address<T, First>(first: *const First) -> Pin<&'static T> {
    // SAFETY: by the caller, there is a `T` that is borrowed for ever.
    Pin::static_ref(unsafe { &*first.cast::<T>() })
}
