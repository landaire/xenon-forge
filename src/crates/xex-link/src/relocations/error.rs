use thiserror::Error;

/// A relocation that rules out moving the module.
#[derive(Debug, Error)]
pub enum ElfRelocationError {
    #[error("the ELF has no relocations; link it with --emit-relocs")]
    NoElfRelocations,
    #[error("relocation type {r_type} at {va:#010x} is not supported in a relocatable module")]
    UnsupportedElfType { r_type: u32, va: u32 },
    #[error("the relocation at {va:#010x} is outside its section")]
    OutsideSection { va: u32 },
    #[error("the relocation at {va:#010x} refers to an unreadable symbol")]
    BadSymbol { va: u32 },
    #[error(
        "the relocation at {va:#010x} refers to the absolute symbol {name:?}, whose value {value:#010x} lies in the image; define it inside a section"
    )]
    AbsoluteAddress { va: u32, name: String, value: u32 },
    #[error("the field at {va:#010x} holds {actual:#x}, not {expected:#x}, the address that its relocation gives")]
    UnexpectedField { va: u32, expected: u32, actual: u32 },
    #[error("the branch at {va:#010x} reaches {expected:#010x} through code that the linker added")]
    LinkerThunk { va: u32, expected: u32 },
    #[error("the function table entry at {va:#010x} has no relocation of its function address")]
    UnrelocatedFunction { va: u32 },
}
