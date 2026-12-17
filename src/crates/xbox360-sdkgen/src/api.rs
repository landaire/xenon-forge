//! API descriptions: the exports of an import library with their C
//! prototypes, read from TOML, and the ABI class of each value.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use serde::Deserialize;

use crate::error::Error;
use crate::model::LIBRARIES;
use crate::model::Scalar;

/// An API description file.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Description {
    /// The built-in import library: `xboxkrnl`, `xam` or `xbdm`.
    pub library: String,
    /// Headers that the generated header includes, as `#include <...>`.
    #[serde(default)]
    pub includes: Vec<String>,
    /// C text that the generated header holds after the includes, such as
    /// the types that the prototypes need.
    pub prelude: Option<String>,
    #[serde(default)]
    pub types: BTreeMap<String, Class>,
    #[serde(default, rename = "export")]
    pub exports: Vec<Export>,
}

/// A file of ABI classes only.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Types {
    pub types: BTreeMap<String, Class>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Export {
    pub ordinal: u16,
    pub name: String,
    pub doc: Option<String>,
    /// The result type of a function.
    pub returns: Option<String>,
    /// The parameter declarations of a function, each with a name.
    pub params: Option<Vec<String>>,
    #[serde(default)]
    pub variadic: bool,
    #[serde(default)]
    pub noreturn: bool,
    /// A function that only powerpc64 code can call, because the powerpc
    /// (SysV) thunk cannot pass its arguments to the export. The ppc32
    /// thunk library leaves it out; generating it fails for any other
    /// function that its thunk cannot pass.
    #[serde(default)]
    pub ppc64_only: bool,
    /// The object type of a data export; `void` when it is not established.
    pub variable: Option<String>,
}

/// How the calling conventions pass a value of a type.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Void,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
    Ptr,
}

impl Class {
    /// The value as the thunks pass it; `None` for `void`.
    pub fn scalar(self) -> Option<Scalar> {
        let int = |size, signed| Some(Scalar::Int { size, signed });
        match self {
            Class::Void => None,
            Class::I8 => int(1, true),
            Class::U8 => int(1, false),
            Class::I16 => int(2, true),
            Class::U16 => int(2, false),
            Class::I32 => int(4, true),
            Class::U32 | Class::Ptr => int(4, false),
            Class::I64 | Class::U64 => Some(Scalar::Int64),
            Class::F32 => Some(Scalar::Float),
            Class::F64 => Some(Scalar::Double),
        }
    }

    /// The Rust type of the class; pointers are untyped.
    pub fn rust(self) -> &'static str {
        match self {
            Class::Void => "()",
            Class::I8 => "i8",
            Class::U8 => "u8",
            Class::I16 => "i16",
            Class::U16 => "u16",
            Class::I32 => "i32",
            Class::U32 => "u32",
            Class::I64 => "i64",
            Class::U64 => "u64",
            Class::F32 => "f32",
            Class::F64 => "f64",
            Class::Ptr => "*mut core::ffi::c_void",
        }
    }
}

/// The C types the PowerPC targets define; `char` is unsigned there.
const BUILTIN_TYPES: [(&str, Class); 22] = [
    ("void", Class::Void),
    ("char", Class::U8),
    ("signed char", Class::I8),
    ("unsigned char", Class::U8),
    ("_Bool", Class::U8),
    ("short", Class::I16),
    ("signed short", Class::I16),
    ("unsigned short", Class::U16),
    ("int", Class::I32),
    ("signed", Class::I32),
    ("signed int", Class::I32),
    ("unsigned", Class::U32),
    ("unsigned int", Class::U32),
    ("long", Class::I32),
    ("signed long", Class::I32),
    ("unsigned long", Class::U32),
    ("long long", Class::I64),
    ("signed long long", Class::I64),
    ("unsigned long long", Class::U64),
    ("float", Class::F32),
    ("double", Class::F64),
    ("long double", Class::F64),
];

/// A checked description.
pub struct Api {
    pub library: String,
    /// The index of the library in the import records.
    pub index: u32,
    pub includes: Vec<String>,
    pub prelude: Option<String>,
    pub exports: Vec<ApiExport>,
}

pub struct ApiExport {
    pub ordinal: u16,
    pub name: String,
    pub doc: Option<String>,
    pub kind: ExportKind,
}

pub enum ExportKind {
    Function(Prototype),
    /// A data export of this object type; `None` when it is not established.
    Variable(Option<String>),
    /// An export without an established prototype.
    Unknown,
}

pub struct Prototype {
    pub returns: String,
    pub result: Class,
    pub params: Vec<Parameter>,
    pub variadic: bool,
    pub noreturn: bool,
    pub ppc64_only: bool,
}

pub struct Parameter {
    /// The C declaration, with the name.
    pub declaration: String,
    pub name: String,
    pub class: Class,
}

impl ApiExport {
    /// Whether the export has a declaration: a prototype or a data slot.
    pub fn is_declared(&self) -> bool {
        !matches!(self.kind, ExportKind::Unknown)
    }
}

/// Every type name of `descriptions` and `types` with its class. A name
/// given two classes is an error.
pub fn merge_types<'a>(
    tables: impl IntoIterator<Item = &'a BTreeMap<String, Class>>,
) -> Result<BTreeMap<String, Class>, Error> {
    let mut merged = BTreeMap::new();
    for table in tables {
        for (name, class) in table {
            if let Some(previous) = merged.insert(name.clone(), *class) {
                if previous != *class {
                    return Err(Error::TypeConflict(name.clone()));
                }
            }
        }
    }
    Ok(merged)
}

impl Api {
    /// Check `description` and classify its values with `types`.
    pub fn new(description: Description, types: &BTreeMap<String, Class>) -> Result<Self, Error> {
        let index = LIBRARIES
            .iter()
            .find(|(name, _, _)| *name == description.library)
            .map(|(_, _, index)| *index)
            .ok_or_else(|| Error::UnknownLibrary(description.library.clone()))?;
        let mut names = BTreeSet::new();
        let mut ordinals = BTreeSet::new();
        let mut exports = Vec::with_capacity(description.exports.len());
        for export in description.exports {
            let context = |error| Error::Export { name: export.name.clone(), error: Box::new(error) };
            if !is_identifier(&export.name) {
                return Err(context(Error::Name));
            }
            if export.ordinal == 0 {
                return Err(context(Error::OrdinalZero));
            }
            if !names.insert(export.name.clone()) {
                return Err(context(Error::DuplicateName));
            }
            if !ordinals.insert(export.ordinal) {
                return Err(context(Error::DuplicateOrdinal(export.ordinal)));
            }
            let kind = match (&export.returns, &export.params, &export.variable) {
                (Some(returns), params, None) => {
                    let params = params
                        .iter()
                        .flatten()
                        .map(|declaration| parameter(declaration, types))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(context)?;
                    if export.variadic && params.is_empty() {
                        return Err(context(Error::VariadicWithoutParameter));
                    }
                    ExportKind::Function(Prototype {
                        result: class(returns, types).map_err(context)?,
                        returns: returns.clone(),
                        params,
                        variadic: export.variadic,
                        noreturn: export.noreturn,
                        ppc64_only: export.ppc64_only,
                    })
                }
                (None, None, Some(variable)) if !export.variadic && !export.noreturn && !export.ppc64_only => {
                    if variable == "void" {
                        ExportKind::Variable(None)
                    } else {
                        ExportKind::Variable(Some(variable.clone()))
                    }
                }
                (None, None, None) if !export.variadic && !export.noreturn && !export.ppc64_only => ExportKind::Unknown,
                _ => return Err(context(Error::Shape)),
            };
            exports.push(ApiExport { ordinal: export.ordinal, name: export.name, doc: export.doc, kind });
        }
        exports.sort_by_key(|export| export.ordinal);
        Ok(Self {
            library: description.library,
            index,
            includes: description.includes,
            prelude: description.prelude,
            exports,
        })
    }
}

fn is_identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// The tokens of C declaration text: identifiers, numbers and punctuation.
pub fn tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(|c: char| !c.is_ascii_whitespace()) {
        rest = &rest[start..];
        let end = if rest.starts_with("...") {
            3
        } else if rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
            rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len())
        } else {
            rest.chars().next().map_or(1, char::len_utf8)
        };
        tokens.push(&rest[..end]);
        rest = &rest[end..];
    }
    tokens
}

const QUALIFIERS: [&str; 4] = ["const", "volatile", "restrict", "__restrict"];

/// The class of a type: a pointer, array or function type is a pointer, a
/// name is a C type or one of `types`.
pub fn class(text: &str, types: &BTreeMap<String, Class>) -> Result<Class, Error> {
    let tokens = tokens(text);
    if tokens.iter().any(|token| matches!(*token, "*" | "[" | "(")) {
        return Ok(Class::Ptr);
    }
    let name = tokens.iter().filter(|token| !QUALIFIERS.contains(token)).copied().collect::<Vec<_>>().join(" ");
    if let Some((_, class)) = BUILTIN_TYPES.iter().find(|(builtin, _)| *builtin == name) {
        return Ok(*class);
    }
    if name.starts_with("struct ") || name.starts_with("union ") {
        return Err(Error::Aggregate(name));
    }
    types.get(&name).copied().ok_or(Error::UnknownType(name))
}

/// A parameter declaration: the name is the identifier after the `(*` of a
/// function pointer, the identifier before the first `[` of an array, or the
/// last identifier.
fn parameter(declaration: &str, types: &BTreeMap<String, Class>) -> Result<Parameter, Error> {
    let tokens = tokens(declaration);
    let unnamed = || Error::UnnamedParameter(declaration.to_owned());
    let position = if let Some(open) = tokens.iter().position(|token| *token == "(") {
        tokens[open + 1..]
            .iter()
            .position(|token| is_identifier(token) && !QUALIFIERS.contains(token))
            .map(|offset| open + 1 + offset)
    } else {
        let end = tokens.iter().position(|token| *token == "[").unwrap_or(tokens.len());
        end.checked_sub(1)
    }
    .ok_or_else(unnamed)?;
    let name = tokens[position];
    let type_tokens =
        tokens.iter().enumerate().filter(|(index, _)| *index != position).map(|(_, token)| *token).collect::<Vec<_>>();
    if !is_identifier(name)
        || QUALIFIERS.contains(&name)
        || BUILTIN_TYPES.iter().any(|(builtin, _)| builtin.split(' ').any(|word| word == name))
        || !type_tokens.iter().any(|token| is_identifier(token))
    {
        return Err(unnamed());
    }
    Ok(Parameter {
        declaration: declaration.to_owned(),
        name: name.to_owned(),
        class: class(&type_tokens.join(" "), types)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types() -> BTreeMap<String, Class> {
        BTreeMap::from([
            ("ULONG".to_owned(), Class::U32),
            ("PVOID".to_owned(), Class::Ptr),
            ("LONGLONG".to_owned(), Class::I64),
        ])
    }

    #[test]
    fn classifies_parameters() {
        let types = types();
        let cases = [
            ("ULONG Count", "Count", Class::U32),
            ("const ULONG Count", "Count", Class::U32),
            ("PVOID Buffer", "Buffer", Class::Ptr),
            ("unsigned long long Time", "Time", Class::U64),
            ("char Letter", "Letter", Class::U8),
            ("const char *Format", "Format", Class::Ptr),
            ("ULONG Table[4]", "Table", Class::Ptr),
            ("VOID (*Routine)(PVOID Context)", "Routine", Class::Ptr),
            ("struct _FOO *Foo", "Foo", Class::Ptr),
            ("LONGLONG Interval", "Interval", Class::I64),
        ];
        for (declaration, name, class) in cases {
            let parameter = parameter(declaration, &types).unwrap();
            assert_eq!((parameter.name.as_str(), parameter.class), (name, class), "{declaration}");
        }
    }

    #[test]
    fn rejects_parameters_it_cannot_pass() {
        let types = types();
        for declaration in ["ULONG", "unsigned long", "struct _FOO Foo", "FOO Foo", "PVOID *"] {
            assert!(parameter(declaration, &types).is_err(), "{declaration}");
        }
    }
}
