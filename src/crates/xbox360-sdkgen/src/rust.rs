//! Rust declarations of the APIs for code without bindings of the C
//! headers: each value by its ABI class, every pointer untyped.

use std::fmt::Write;

use crate::api::Api;
use crate::api::Class;
use crate::api::ExportKind;

const KEYWORDS: [&str; 51] = [
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate", "do", "dyn", "else",
    "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in", "let", "loop", "macro", "match", "mod",
    "move", "mut", "override", "priv", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
    "true", "try", "type", "typeof", "unsafe", "unsized", "use", "virtual", "where", "while",
];

/// The declarations of `apis`, starting with the `banner` comment. Data
/// imports are `ImportedVariable`s of `sys`, the path of xbox360-sys.
pub fn rust(apis: &[Api], banner: &str, sys: &str) -> String {
    let mut out = format!("// {banner}\n\n#[allow(non_snake_case, non_upper_case_globals)]\nunsafe extern \"C\" {{\n");
    let mut ordinals = String::new();
    for api in apis {
        let library = api.library.to_ascii_uppercase();
        for export in &api.exports {
            let name = &export.name;
            if export.is_declared() {
                for line in export.doc.as_deref().unwrap_or_default().trim().lines() {
                    let line = line.trim();
                    if line.is_empty() {
                        out.push_str("    ///\n");
                    } else {
                        let _ = writeln!(out, "    /// {line}");
                    }
                }
            }
            match &export.kind {
                ExportKind::Function(prototype) => {
                    let mut parameters = prototype
                        .params
                        .iter()
                        .map(|parameter| {
                            let name = &parameter.name;
                            let separator = if KEYWORDS.contains(&name.as_str()) { "_" } else { "" };
                            format!("{name}{separator}: {}", parameter.class.rust())
                        })
                        .collect::<Vec<_>>();
                    if prototype.variadic {
                        parameters.push("...".to_owned());
                    }
                    let result = match (prototype.noreturn, prototype.result) {
                        (true, _) => " -> !".to_owned(),
                        (false, Class::Void) => String::new(),
                        (false, class) => format!(" -> {}", class.rust()),
                    };
                    if prototype.ppc64_only {
                        out.push_str("    #[cfg(target_arch = \"powerpc64\")]\n");
                    }
                    let _ = writeln!(out, "    pub fn {name}({}){result};", parameters.join(", "));
                }
                ExportKind::Variable(_) => {
                    let _ = writeln!(
                        out,
                        "    #[link_name = \"__imp_{name}\"]\n    pub static {name}: {sys}::ImportedVariable<core::ffi::c_void>;"
                    );
                }
                ExportKind::Unknown => {
                    let _ = writeln!(
                        ordinals,
                        "/// No established prototype.\n#[allow(non_upper_case_globals)]\npub const {library}_ORDINAL_{name}: u16 = {:#05x};",
                        export.ordinal
                    );
                }
            }
        }
    }
    out.push_str("}\n");
    if !ordinals.is_empty() {
        out.push('\n');
        out.push_str(&ordinals);
    }
    out
}
