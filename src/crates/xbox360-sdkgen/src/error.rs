use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Read { path: PathBuf, source: std::io::Error },
    #[error("{path}: {source}")]
    Write { path: PathBuf, source: std::io::Error },
    #[error("{path}: {source}")]
    Parse { path: PathBuf, source: Box<toml::de::Error> },
    #[error("{path}: {source}")]
    Description { path: PathBuf, source: Box<Error> },
    #[error("unknown import library `{0}`")]
    UnknownLibrary(String),
    #[error("type `{0}` has two classes")]
    TypeConflict(String),
    #[error("{name}: {error}")]
    Export { name: String, error: Box<Error> },
    #[error("the name is not a C identifier")]
    Name,
    #[error("ordinal 0")]
    OrdinalZero,
    #[error("another export has the name")]
    DuplicateName,
    #[error("another export has ordinal {0:#x}")]
    DuplicateOrdinal(u16),
    #[error("an export has `returns` and `params`, `variable`, or neither")]
    Shape,
    #[error("a variadic function needs a parameter")]
    VariadicWithoutParameter,
    #[error("parameter `{0}` has no name")]
    UnnamedParameter(String),
    #[error("`{0}` passes by value; the generator passes integers, floating-point values and pointers")]
    Aggregate(String),
    #[error("type `{0}` has no class; add it to [types]")]
    UnknownType(String),
    #[error("{name} is also a {library} export with ordinal {ordinal:#x}")]
    NameInBase { name: String, library: String, ordinal: u16 },
    #[error("thunks: {0}")]
    Thunks(String),
    #[error("--api and --header must be given the same number of times")]
    HeaderCount,
}
