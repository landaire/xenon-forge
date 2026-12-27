//! Drivers for the Xbox 360 kernel, in modules that a xenonite kernel loads
//! when it starts.
//!
//! [`usb`] is for the drivers of USB devices. What every kind of driver needs
//! is beside it: [`module!`] defines the entry point of the module and
//! registers its drivers, [`thread!`] gives it a thread, [`Lock`] and
//! [`SpinLock`] are for what several threads change, [`PoolBox`] is a value in
//! the kernel's pool, [`PhysicalMemory`] is memory that a device can reach,
//! [`Failure`] is a status of the kernel, [`debug_print!`] prints, and `panic`
//! stops as a driver has to.
//!
//! The crate needs neither the standard library nor an allocator. On other
//! systems than the console it compiles for tests, which define the
//! functions of the kernel.

// Buck2 links doctests with a static library of the crate, which needs the
// panic handler of the standard library.
#![cfg_attr(any(target_os = "xbox360", xbox360_docs), no_std)]
// The crate documentation links console-only items, which other targets
// lack unless built with `--cfg xbox360_docs`.
#![cfg_attr(
    not(any(target_os = "xbox360", xbox360_docs)),
    allow(rustdoc::broken_intra_doc_links)
)]

mod entry;
mod failure;
mod kernel;
mod lock;
mod memory;
pub mod module;
#[cfg(any(target_os = "xbox360", xbox360_docs))]
mod panic;
#[doc(hidden)]
pub mod pinned;
mod pool;
pub mod print;
mod spin_lock;
#[doc(hidden)]
pub mod thread;
pub mod usb;

pub use crate::failure::Failure;
pub use crate::lock::Lock;
pub use crate::lock::Locked;
pub use crate::memory::PhysicalMemory;
#[cfg(any(target_os = "xbox360", xbox360_docs))]
pub use crate::panic::panic;
pub use crate::pool::PoolBox;
pub use crate::print::debug_print_text;
pub use crate::spin_lock::SpinLock;
pub use crate::thread::Thread;
pub use crate::thread::ThreadClass;
pub use crate::thread::ThreadId;
pub use crate::thread::sleep;

/// The raw bindings this crate is built on.
pub use xbox360_sys as sys;
