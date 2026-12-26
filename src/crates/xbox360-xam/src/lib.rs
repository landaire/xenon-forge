//! XAM: controllers, user interface, content packages, users and profiles,
//! notifications, system settings and system resource locators.
//!
//! The signatures and structure layouts of these modules come from Xenia's
//! implementations of the exports. Each module states what was checked
//! only against Xenia.
//!
//! # For contributors
//!
//! A loan in a type (a lifetime, `PhantomData<&'a T>`, a `&mut` in a field)
//! is never the only protection of memory that the system reads or writes
//! after the call returns. Safe code can end the loan without running `Drop`,
//! with `core::mem::forget` for example, and free the memory while XAM still
//! uses it. Do one of these instead:
//!
//! - pass a call that copies its input at once a plain reference, and state
//!   where that was checked;
//! - own the memory, `'static` and at a stable address, and release it only
//!   when XAM is done with it (`music::StableBuffer`);
//! - keep it in a pinned value whose `Drop` waits for XAM
//!   ([`AsyncOperation`]);
//! - make the function `unsafe` and say how long the caller keeps the memory.
//!
//! When it is not known whether XAM keeps an address, assume that it does.

#![no_std]
#![cfg(any(target_os = "xbox360", xbox360_docs))]

pub mod content;
pub mod input;
pub mod media;
pub mod media_library;
pub mod music;
pub mod notify;
pub mod net;
mod overlapped;
pub mod profile;
pub mod resource;
pub mod system;
pub mod title;
pub mod ui;
pub mod user;
mod wide;

pub use xbox360_sys::xam::UserIndex;

pub use self::overlapped::AsyncOperation;
pub use self::overlapped::AsyncState;

pub use self::wide::WideCStr;
pub use self::wide::encode_utf16;
pub use self::wide::utf16_length;
