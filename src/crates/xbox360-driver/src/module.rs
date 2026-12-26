//! Modules: the entry point, which registers the drivers of a module.

use core::ffi::CStr;

use xbox360_sys::xboxkrnl::Boolean;
use xbox360_sys::xboxkrnl::DllEntryReason;

use crate::Failure;
use crate::kernel;

/// The module that is loaded, for the functions that ask for it.
#[derive(Debug, Clone, Copy)]
pub struct Module {
    handle: u32,
}

impl Module {
    /// # Safety
    ///
    /// `handle` is what the loader passed to the entry point of the module
    /// that this code is in.
    unsafe fn from_handle(handle: u32) -> Self {
        Self { handle }
    }

    /// The bytes of a resource, as the `resources` of the build name it. They
    /// are part of the module, so they stay as long as its code.
    pub fn section(&self, name: &CStr) -> Result<&'static [u8], Failure> {
        let mut address = core::ptr::null();
        let mut length = 0;

        // SAFETY: the handle is that of this module, and the other addresses
        // are valid for the call.
        let status = unsafe {
            kernel::XexGetModuleSection(
                self.handle,
                name.as_ptr().cast(),
                &mut address,
                &mut length,
            )
        };
        Failure::check(status)?;
        if address.is_null() || length == 0 {
            return Ok(&[]);
        }

        // SAFETY: the kernel looks only at the resources that the header of
        // the module lists (`XexGetModuleSection`), so not at sections such as
        // `.data`. After a success the address is that of one in the image,
        // which is smaller than `isize::MAX`, and nothing writes to it.
        Ok(unsafe { core::slice::from_raw_parts(address, length as usize) })
    }
}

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
    unsafe fn prepare(module: Module) -> Result<Self::Prepared, Failure>;
}

/// A [`Component`] that only has to be registered.
#[doc(hidden)]
pub trait Prepared: Sized {
    /// How many registrations [`try_register`](Self::try_register) makes. A
    /// module can have one: the first could not be taken back when another
    /// fails.
    const REFUSABLE: usize = 0;

    /// Makes the registration that can fail. It comes before every
    /// [`register`](Self::register).
    fn try_register(&mut self) -> Result<(), Failure> {
        Ok(())
    }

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

    unsafe fn prepare(module: Module) -> Result<Self::Prepared, Failure> {
        // SAFETY: by the caller, for both.
        let first = unsafe { First::prepare(module) }?;

        // SAFETY: as above.
        match unsafe { Rest::prepare(module) } {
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
    const REFUSABLE: usize = First::REFUSABLE + Rest::REFUSABLE;

    fn try_register(&mut self) -> Result<(), Failure> {
        self.0.try_register()?;
        self.1.try_register()
    }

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

    unsafe fn prepare(_module: Module) -> Result<(), Failure> {
        Ok(())
    }
}

impl Prepared for () {
    fn register(self) {}

    fn discard(self) {}
}

/// How many registrations of `C` can fail.
#[doc(hidden)]
pub const fn refusable<C>() -> usize
where
    C: Component,
{
    C::Prepared::REFUSABLE
}

/// The entry point of a module: registers `C` when the module is loaded, or
/// nothing of it, and has the module unloaded, if a part fails.
///
/// # Safety
///
/// The loader calls, with these arguments.
#[doc(hidden)]
pub unsafe fn enter<C>(module: u32, reason: u32) -> Boolean
where
    C: Component,
{
    // Nothing asks for a module to be unloaded that stays registered.
    if DllEntryReason::from_raw(reason) != Some(DllEntryReason::ProcessAttach) {
        return Boolean::from(true);
    }

    #[cfg(any(target_os = "xbox360", xbox360_docs))]
    crate::panic::set_loading(true);

    // SAFETY: the loader calls with this reason once, on its thread, and the
    // handle is its argument.
    let prepared = unsafe { C::prepare(Module::from_handle(module)) };
    let loaded = match prepared {
        Ok(mut prepared) => {
            let registered = prepared.try_register().is_ok();
            if registered {
                prepared.register();
            } else {
                prepared.discard();
            }

            registered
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
/// #     unsafe fn prepare(
/// #         _: xbox360_driver::module::Module,
/// #     ) -> Result<(), xbox360_driver::Failure> { Ok(()) }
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

        const _: () = ::core::assert!(
            $crate::module::refusable::<$crate::__components!($($driver),+)>() <= 1,
            "a module has only one driver whose registration can fail, such as a volume"
        );

        $crate::__start!(__driver_module_enter);

        #[doc(hidden)]
        pub unsafe extern "C" fn __driver_module_enter(
            module: u32,
            reason: u32,
            _reserved: u32,
        ) -> $crate::sys::xboxkrnl::Boolean {
            // SAFETY: only the loader calls the entry point.
            unsafe { $crate::module::enter::<$crate::__components!($($driver),+)>(module, reason) }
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
