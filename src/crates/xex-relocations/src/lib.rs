//! Relocatable XEX files.
//!
//! The console's loader maps a module only at the load address in its signed
//! headers. A relocatable XEX also lists the fields that change with that
//! address, in the optional header [`HEADER_KEY`], so that the module can move
//! without another link: [`rebase`] writes the file that a link at another
//! address gives. The loader of the console ignores the header.
//!
//! A linker knows the fields. [`attach`] adds those that the caller has read
//! from it, and [`attach_pe`] reads them from a PE file of the Xbox 360 SDK,
//! whose linker keeps them unless it runs with /FIXED. ImageXex does not carry
//! them over to the XEX.

mod error;
mod pe;
mod relocation;
mod xex;

pub use crate::error::RelocationError;
pub use crate::pe::pe_relocations;
pub use crate::relocation::FieldOrder;
pub use crate::relocation::HEADER_KEY;
pub use crate::relocation::Relocation;
pub use crate::relocation::Relocations;
pub use crate::xex::align_imports;
pub use crate::xex::attach;
pub use crate::xex::attach_pe;
pub use crate::xex::image_relocations;
pub use crate::xex::import_libraries;
pub use crate::xex::parse;
pub use crate::xex::rebase;
