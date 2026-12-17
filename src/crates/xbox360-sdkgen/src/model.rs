//! The imports, custom import libraries and hypercalls that the thunk
//! library is generated from, by how the calling conventions pass their
//! values.

/// Built-in import libraries: the name of `XBOX360_IMPORT` and of the API
/// descriptions, the module, and the index in the import records, the
/// position of the library in xex-link's `LIBRARIES`.
pub const LIBRARIES: [(&str, &str, u32); 3] =
    [("xboxkrnl", "xboxkrnl.exe", 0), ("xam", "xam.xex", 1), ("xbdm", "xbdm.xex", 2)];

pub struct Scanned {
    pub libraries: Vec<CustomLibrary>,
    pub imports: Vec<Import>,
    pub hypercalls: Vec<Hypercall>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomLibrary {
    pub ident: String,
    pub module_name: String,
    pub import_id: u32,
    pub version: u32,
    pub min_version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ImportLibrary {
    Builtin(u32),
    Custom(String),
}

pub struct Import {
    pub name: String,
    pub library: ImportLibrary,
    pub ordinal: u16,
    pub kind: ImportKind,
}

pub struct Hypercall {
    pub name: String,
    pub number: u16,
    pub function: Function,
}

pub enum ImportKind {
    Function(Function),
    /// A data import slot, `__imp_<export>`.
    Variable,
}

impl Import {
    /// The import record for a built-in library: `type<<24 | library<<16 | ordinal`,
    /// type 1 for a function thunk and 0 for a data slot.
    pub fn builtin_record(&self) -> Option<u32> {
        let ImportLibrary::Builtin(library) = self.library else {
            return None;
        };
        let kind = match self.kind {
            ImportKind::Function(_) => 1,
            ImportKind::Variable => 0,
        };
        Some((kind << 24) | (library << 16) | u32::from(self.ordinal))
    }
}

pub struct Function {
    pub parameters: Vec<Scalar>,
    pub variadic: bool,
    pub result: Option<Scalar>,
    pub noreturn: bool,
    /// Only powerpc64 code calls it: the ppc32 thunk library leaves it out.
    pub ppc64_only: bool,
}

/// A C argument or result, by how the calling conventions pass it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scalar {
    /// An integer, enum or pointer of 1, 2 or 4 bytes.
    Int {
        size: u8,
        signed: bool,
    },
    /// An 8-byte integer.
    Int64,
    Float,
    Double,
}
