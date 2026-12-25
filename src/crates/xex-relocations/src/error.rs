use thiserror::Error;

#[derive(Debug, Error)]
pub enum RelocationError {
    #[error("the image has no PE header")]
    NoPeHeader,
    #[error("the PE file has no base relocations; link it without /FIXED")]
    NoPeRelocations,
    #[error("the base relocations of the PE file are malformed at image offset {offset:#x}")]
    MalformedPeRelocations { offset: u32 },
    #[error("base relocation type {kind} of the PE file at image offset {offset:#x} is not supported")]
    UnsupportedPeType { kind: u16, offset: u32 },
    #[error("the PE file and the XEX hold different bytes at image offset {offset:#x}; the XEX was not made from it")]
    ImageMismatch { offset: u32 },
    #[error("the relocated fields at image offsets {first:#x} and {second:#x} overlap")]
    Overlap { first: u32, second: u32 },
    #[error("the relocated field at image offset {offset:#x} is outside the image")]
    OutsideImage { offset: u32 },
    #[error("the relocation header is malformed at offset {offset:#x}")]
    MalformedHeader { offset: usize },
    #[error("the XEX has no relocation header, so it was not built as a relocatable module")]
    NotRelocatable,
    #[error("load addresses {from:#010x} and {to:#010x} are not both multiples of 64 KB")]
    UnalignedMove { from: u32, to: u32 },
    #[error("the headers of the XEX are malformed: {what}")]
    MalformedXex { what: &'static str },
    #[error("the import libraries of the XEX are malformed")]
    MalformedImports,
    #[error("the module imports more from one other module than the 4 KB that the hypervisor hashes at once")]
    ImportsTooLarge,
    #[error("the resource table of the XEX is malformed")]
    MalformedResources,
    #[error(
        "the headers with the relocations take {len:#x} bytes, more than the 0x10000 that the loader reads; build with optimizations or split the module"
    )]
    HeadersTooLarge { len: usize },
    #[error("the development signing key is not available")]
    SigningKey(#[source] xecrypt::Error),
    /// xex2 reports through a release of rootcause that the callers do not
    /// share, so its report crosses as text.
    #[error("the XEX cannot be read or written: {report}")]
    Xex { report: String },
}
