//! Generates the import declarations of Xbox 360 import libraries from API
//! descriptions: a C header per description, the thunk library that C and
//! Rust code link to call the imports, and Rust declarations.
//!
//! An API description (TOML, [`api::Description`]) lists the exports of
//! `xboxkrnl`, `xam` or `xbdm` by ordinal and name with their C prototype,
//! the object type of a data export, or neither when the prototype is not
//! established. The thunks need the ABI class of each value: a type with
//! `*`, `[` or `(` is a pointer, a C type has its class, and each other type
//! name needs an entry in a `[types]` table.

pub mod api;
pub mod error;
pub mod header;
pub mod model;
pub mod rust;
pub mod thunks;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::api::Api;
use crate::api::Class;
use crate::api::Description;
use crate::api::ExportKind;
use crate::api::Types;
use crate::error::Error;
use crate::model::Function;
use crate::model::Import;
use crate::model::ImportKind;
use crate::model::ImportLibrary;
use crate::model::Scanned;

fn read_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, Error> {
    let text = fs::read_to_string(path).map_err(|source| Error::Read { path: path.to_owned(), source })?;
    toml::from_str(&text).map_err(|source| Error::Parse { path: path.to_owned(), source: Box::new(source) })
}

pub fn read_description(path: &Path) -> Result<Description, Error> {
    read_toml(path)
}

pub fn read_types(path: &Path) -> Result<BTreeMap<String, Class>, Error> {
    read_toml::<Types>(path).map(|types| types.types)
}

/// Drop the exports of `apis` that a `base` API declares under the same
/// library and ordinal, for an SDK that adds to another. An export that
/// takes the name of a different base export is an error.
pub fn without_base(apis: &mut [Api], base: &[Api]) -> Result<(), Error> {
    let mut declared = BTreeMap::new();
    let mut names = BTreeMap::new();
    for api in base {
        for export in &api.exports {
            names.insert(export.name.as_str(), (api.library.as_str(), export.ordinal));
            if export.is_declared() {
                declared.insert((api.library.as_str(), export.ordinal), ());
            }
        }
    }
    for api in apis {
        let library = api.library.clone();
        api.exports.retain(|export| !declared.contains_key(&(library.as_str(), export.ordinal)));
        for export in &api.exports {
            if let Some((base_library, ordinal)) = names.get(export.name.as_str()) {
                if (*base_library, *ordinal) != (library.as_str(), export.ordinal) {
                    return Err(Error::NameInBase {
                        name: export.name.clone(),
                        library: (*base_library).to_owned(),
                        ordinal: *ordinal,
                    });
                }
            }
        }
    }
    Ok(())
}

/// The imports of the thunk library: a function for each export with a
/// prototype and a slot for each data export, sorted by symbol name.
pub fn imports(apis: &[Api]) -> Result<Scanned, Error> {
    let mut imports = BTreeMap::new();
    for api in apis {
        for export in &api.exports {
            let (name, kind) = match &export.kind {
                ExportKind::Function(prototype) => {
                    let parameters = prototype
                        .params
                        .iter()
                        .map(|parameter| {
                            parameter.class.scalar().ok_or_else(|| Error::Export {
                                name: export.name.clone(),
                                error: Box::new(Error::UnknownType(format!("void parameter {}", parameter.name))),
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let function = Function {
                        parameters,
                        variadic: prototype.variadic,
                        result: prototype.result.scalar(),
                        noreturn: prototype.noreturn,
                        ppc64_only: prototype.ppc64_only,
                    };
                    (export.name.clone(), ImportKind::Function(function))
                }
                ExportKind::Variable(_) => (format!("__imp_{}", export.name), ImportKind::Variable),
                ExportKind::Unknown => continue,
            };
            let import = Import {
                name: name.clone(),
                library: ImportLibrary::Builtin(api.index),
                ordinal: export.ordinal,
                kind,
            };
            if imports.insert(name.clone(), import).is_some() {
                return Err(Error::Export { name, error: Box::new(Error::DuplicateName) });
            }
        }
    }
    Ok(Scanned { libraries: Vec::new(), imports: imports.into_values().collect(), hypercalls: Vec::new() })
}

/// The include guard of a header written to `path`: its last two path
/// components, upper case, every other character an underscore.
pub fn guard(path: &Path) -> String {
    let mut components = path
        .components()
        .rev()
        .take(2)
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    components.reverse();
    let mut guard = String::from("XBOX360_API_");
    guard.extend(
        components.join("_").chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }),
    );
    guard
}
