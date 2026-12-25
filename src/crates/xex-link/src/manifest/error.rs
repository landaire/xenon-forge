use std::num::ParseIntError;
use std::path::PathBuf;

use thiserror::Error;
use xex2::opt::ModuleFlags;

use crate::kind::ModuleKind;
use crate::layout::LOAD_ADDRESS_ALIGN;

#[derive(Debug, Error)]
#[error("manifest {}: {kind}", path.display())]
pub struct ManifestError {
    pub path: PathBuf,
    pub kind: ManifestErrorKind,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ManifestErrorKind {
    #[error("{}{message}", location_prefix(.location))]
    Parse { location: Option<Location>, message: String },
    #[error("{location}: invalid {key} {value:?}: {reason}")]
    InvalidVersion { key: ManifestKey, value: String, location: Location, reason: VersionError },
    #[error("{location}: invalid {key} entry {name:?}; expected a flag name or 0xHEX")]
    InvalidFlag { key: ManifestKey, name: String, location: Location },
    #[error(
        "{}module_flags = [{}] makes {}, but the rule {} makes {kind}; remove module_flags or use {}",
        location_prefix(.location),
        flag_list(.given),
        flags_kind(.given),
        .kind.rule(),
        flags_kind(.given).rule()
    )]
    ContradictsKind { location: Option<Location>, given: ModuleFlags, kind: ModuleKind },
    #[error(
        "{location}: unknown export module {name:?}; expected xboxkrnl.exe, xam.xex, or xbdm.xex, or set library_id = 0xHEX instead for another module"
    )]
    UnknownExportModule { name: String, location: Location },
    #[error("{location}: [exports] sets both module and library_id; set at most one")]
    ConflictingExportLibrary { location: Location },
    #[error("{location}: invalid bounding path {value:?}; expected non-empty printable ASCII")]
    InvalidBoundingPath { value: String, location: Location },
    #[error(
        "{}load address {address:#010x} is not a multiple of {LOAD_ADDRESS_ALIGN:#x}",
        location_prefix(.location)
    )]
    UnalignedLoadAddress { address: u32, location: Option<Location> },
    #[error(
        "{}a relocatable module can move only within 0x90000000-0x9fffffff, and load address {address:#010x} is outside; use {default:#010x}, the default, or another address there, or build the module without relocatable",
        location_prefix(.location)
    )]
    ImmovableLoadAddress { address: u32, default: u32, location: Option<Location> },
    #[error("{location}: page_size {page_size:#x} is neither 0x1000 nor 0x10000")]
    InvalidPageSize { page_size: u32, location: Location },
    #[error("{location}: page_size 0x10000 contradicts SMALL_PAGES in image_flags")]
    ConflictingPageSize { location: Location },
}

/// A setting the loader is known to refuse. xex-link keeps it.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ManifestWarning {
    #[error(
        "{}load address {address:#010x} is outside 0x80000000-0x9fffffff; a development kit refused images elsewhere",
        location_prefix(.location)
    )]
    LoadAddressOutsideImages { address: u32, location: Option<Location> },
    #[error(
        "{}page size {page_size:#x} at load address {address:#010x}; the loader requires {required:#x} there and refuses the image with 0xC000007B",
        location_prefix(.location)
    )]
    PageSizeMismatch { address: u32, page_size: u32, required: u32, location: Option<Location> },
}

/// Version text is dotted `major.minor.build.revision` or a packed `0xHEX`.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum VersionError {
    #[error("expected at most 4 dotted fields")]
    TooManyFields,
    #[error("dotted field {index}: {error}")]
    Field { index: usize, error: ParseIntError },
    #[error("major must be 0..15")]
    MajorRange,
    #[error("minor must be 0..15")]
    MinorRange,
    #[error("revision must be 0..255")]
    RevisionRange,
    #[error("packed version: {0}")]
    Packed(ParseIntError),
}

/// 1-based position of a value in a manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    pub line: usize,
    pub column: usize,
}

impl Location {
    /// Position of byte `offset` in `text`.
    pub fn at(text: &str, offset: usize) -> Self {
        let before = &text[..offset];
        let line_start = before.rfind('\n').map_or(0, |newline| newline + 1);

        Self { line: before.matches('\n').count() + 1, column: before[line_start..].chars().count() + 1 }
    }
}

impl std::fmt::Display for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, column {}", self.line, self.column)
    }
}

/// Manifest key holding a version or a flag list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestKey {
    Version,
    BaseVersion,
    ImportsVersion,
    ImportsMinVersion,
    ExportsMinVersion,
    ImageFlags,
    ModuleFlags,
}

impl std::fmt::Display for ManifestKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Version => "version",
            Self::BaseVersion => "base_version",
            Self::ImportsVersion => "imports.version",
            Self::ImportsMinVersion => "imports.min_version",
            Self::ExportsMinVersion => "exports.min_version",
            Self::ImageFlags => "image_flags",
            Self::ModuleFlags => "module_flags",
        })
    }
}

fn flag_list(flags: &ModuleFlags) -> String {
    flags.iter_names().map(|(name, _)| format!("{name:?}")).collect::<Vec<_>>().join(", ")
}

/// The kind of a module with `flags`, some of [`ModuleKind::FLAGS`].
fn flags_kind(flags: &ModuleFlags) -> ModuleKind {
    match (flags.contains(ModuleFlags::TITLE), flags.contains(ModuleFlags::DLL)) {
        (true, true) => ModuleKind::TitleDll,
        (true, false) => ModuleKind::Title,
        (false, _) => ModuleKind::SystemModule,
    }
}

fn location_prefix(location: &Option<Location>) -> String {
    location.map(|location| format!("{location}: ")).unwrap_or_default()
}
