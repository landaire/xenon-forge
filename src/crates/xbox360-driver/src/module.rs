//! Modules: the entry point, which registers the drivers of a module.

use xbox360_sys::xboxkrnl::Boolean;
use xbox360_sys::xboxkrnl::DllEntryReason;

use crate::Failure;

/// A driver of any kind, as the macro of its kind defines it.
///
/// # Safety
///
/// [`prepare`](Self::prepare) needs no more than its own contract.
#[doc(hidden)]
pub unsafe trait Component {
    type Prepared: Prepared;

    /// Does everything that can fail.
    ///
    /// # Safety
    ///
    /// The loader's thread calls it once.
    unsafe fn prepare() -> Result<Self::Prepared, Failure>;
}

/// A [`Component`] that can be registered without a failure.
#[doc(hidden)]
pub trait Prepared: Sized {
    /// Gives it to the kernel, which keeps it until the console is turned off.
    fn register(self);

    /// Takes the preparation back.
    fn discard(self);
}

/// The driver before the comma and those after it, down to `()`.
// SAFETY: the parts are prepared under the same contract.
unsafe impl<First, Rest> Component for (First, Rest)
where
    First: Component,
    Rest: Component,
{
    type Prepared = (First::Prepared, Rest::Prepared);

    unsafe fn prepare() -> Result<Self::Prepared, Failure> {
        // SAFETY: by the caller, for both.
        let first = unsafe { First::prepare() }?;

        // SAFETY: as above.
        match unsafe { Rest::prepare() } {
            Ok(rest) => Ok((first, rest)),
            Err(failure) => {
                first.discard();
                Err(failure)
            }
        }
    }
}

impl<First, Rest> Prepared for (First, Rest)
where
    First: Prepared,
    Rest: Prepared,
{
    fn register(self) {
        self.0.register();
        self.1.register();
    }

    fn discard(self) {
        self.0.discard();
        self.1.discard();
    }
}

// SAFETY: there is nothing to prepare.
unsafe impl Component for () {
    type Prepared = ();

    unsafe fn prepare() -> Result<(), Failure> {
        Ok(())
    }
}

impl Prepared for () {
    fn register(self) {}

    fn discard(self) {}
}

/// The entry point of a module: registers `C` when the module is loaded, or
/// nothing of it, and has the module unloaded, if a part cannot be prepared.
///
/// # Safety
///
/// The loader calls.
#[doc(hidden)]
pub unsafe fn enter<C>(reason: u32) -> Boolean
where
    C: Component,
{
    // Nothing asks for a module to be unloaded that stays registered.
    if DllEntryReason::from_raw(reason) != Some(DllEntryReason::ProcessAttach) {
        return Boolean::from(true);
    }

    #[cfg(any(target_os = "xbox360", xbox360_docs))]
    crate::panic::set_loading(true);

    // SAFETY: the loader calls with this reason once, on its thread.
    let loaded = match unsafe { C::prepare() } {
        Ok(prepared) => {
            prepared.register();
            true
        }
        Err(_) => false,
    };

    #[cfg(any(target_os = "xbox360", xbox360_docs))]
    crate::panic::set_loading(false);

    Boolean::from(loaded)
}

/// Defines the entry point of a module with the given drivers.
///
/// It prepares all of them, registers them in this order and returns. Nothing
/// of the module's own runs after that, so no failure can unload a module that
/// the kernel has a driver of.
///
/// A driver is listed once. The kernel's list of drivers would not end if it
/// got one twice:
///
/// ```compile_fail,E0119
/// # struct First;
/// # unsafe impl xbox360_driver::module::Component for First {
/// #     type Prepared = ();
/// #     unsafe fn prepare() -> Result<(), xbox360_driver::Failure> { Ok(()) }
/// # }
/// xbox360_driver::module!(First, First);
/// ```
#[macro_export]
macro_rules! module {
    ($($driver:ty),+ $(,)?) => {
        const _: () = {
            // Two for one driver do not compile.
            #[allow(dead_code)]
            trait ListedOnce {}
            $(impl ListedOnce for $driver {})+
        };

        $crate::__start!(__driver_module_enter);

        #[doc(hidden)]
        pub unsafe extern "C" fn __driver_module_enter(
            _module: u32,
            reason: u32,
            _reserved: u32,
        ) -> $crate::sys::xboxkrnl::Boolean {
            // SAFETY: only the loader calls the entry point.
            unsafe { $crate::module::enter::<$crate::__components!($($driver),+)>(reason) }
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __components {
    () => {
        ()
    };
    ($first:ty $(, $rest:ty)*) => {
        ($first, $crate::__components!($($rest),*))
    };
}
