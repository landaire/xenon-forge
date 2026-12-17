//! The C header of an API: a declaration annotated with its library and
//! ordinal for each export with a prototype or a data slot, and the ordinal
//! of each other export.

use std::collections::BTreeSet;
use std::fmt::Write;

use crate::api::Api;
use crate::api::ExportKind;
use crate::api::Prototype;
use crate::api::tokens;

/// Declarations up to this width stay on one line.
const LINE_WIDTH: usize = 100;

/// The header of `api`, guarded by `guard`, starting with the `banner` comment.
pub fn header(api: &Api, banner: &str, guard: &str) -> String {
    let library = api.library.to_ascii_uppercase();
    let mut out = format!("/* {banner} */\n\n#ifndef {guard}\n#define {guard}\n\n");
    for include in &api.includes {
        let _ = writeln!(out, "#include <{include}>");
    }
    if !api.includes.is_empty() {
        out.push('\n');
    }
    let tags = tags(api);
    for tag in &tags {
        let _ = writeln!(out, "{tag};");
    }
    if !tags.is_empty() {
        out.push('\n');
    }
    if let Some(prelude) = &api.prelude {
        out.push_str(prelude.trim_matches('\n'));
        out.push_str("\n\n");
    }
    out.push_str("XBOX360_EXTERN_C_START\n\n");

    for export in &api.exports {
        let name = &export.name;
        let annotation = format!("{library}_IMPORT(0x{:03X})", export.ordinal);
        if export.is_declared() {
            doc(&mut out, export.doc.as_deref());
        }
        match &export.kind {
            ExportKind::Function(prototype) => function(&mut out, &annotation, name, prototype),
            ExportKind::Variable(object) => {
                let slot = format!("__imp_{name}");
                let declaration = match object.as_deref().map(array) {
                    None => format!("void *{slot}"),
                    Some((element, Some(bound))) => format!("{element} (*{slot})[{bound}]"),
                    Some((element, None)) => format!("{}{slot}", pointer_to(element)),
                };
                let _ = writeln!(out, "{annotation} extern {declaration};");
                if object.is_some() {
                    let _ = writeln!(out, "#define {name} (*{slot})");
                }
            }
            ExportKind::Unknown => {
                let _ = writeln!(
                    out,
                    "/* No established prototype. */\n#define {library}_ORDINAL_{name} 0x{:03X}",
                    export.ordinal
                );
            }
        }
        out.push('\n');
    }
    let _ = write!(out, "XBOX360_EXTERN_C_END\n\n#endif /* {guard} */\n");
    out
}

/// `type *`, without a space between stars.
fn pointer_to(element: &str) -> String {
    if element.ends_with('*') { format!("{element}*") } else { format!("{element} *") }
}

/// The element type and bound of `T[N]`, or the type and `None`.
fn array(object: &str) -> (&str, Option<&str>) {
    match object.strip_suffix(']').and_then(|rest| rest.rsplit_once('[')) {
        Some((element, bound)) => (element.trim_end(), Some(bound.trim())),
        None => (object, None),
    }
}

fn doc(out: &mut String, doc: Option<&str>) {
    let Some(doc) = doc.map(str::trim).filter(|doc| !doc.is_empty()) else {
        return;
    };
    if !doc.contains('\n') {
        let _ = writeln!(out, "/** {doc} */");
        return;
    }
    out.push_str("/**\n");
    for line in doc.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            out.push_str(" *\n");
        } else {
            let _ = writeln!(out, " * {line}");
        }
    }
    out.push_str(" */\n");
}

fn function(out: &mut String, annotation: &str, name: &str, prototype: &Prototype) {
    let noreturn = if prototype.noreturn { "DECLSPEC_NORETURN " } else { "" };
    let returns = &prototype.returns;
    let separator = if returns.ends_with('*') { "" } else { " " };
    let ppc64_only = if prototype.ppc64_only { "XBOX360_PPC64_ONLY " } else { "" };
    let head = format!("{annotation} {ppc64_only}{noreturn}{returns}{separator}{name}(");
    let mut parameters = prototype.params.iter().map(|parameter| parameter.declaration.as_str()).collect::<Vec<_>>();
    if prototype.variadic {
        parameters.push("...");
    }
    if parameters.is_empty() {
        let _ = writeln!(out, "{head}VOID);");
        return;
    }
    let line = format!("{head}{});", parameters.join(", "));
    if line.len() <= LINE_WIDTH {
        let _ = writeln!(out, "{line}");
        return;
    }
    out.push_str(&head);
    for (index, parameter) in parameters.iter().enumerate() {
        let end = if index + 1 == parameters.len() { ");" } else { "," };
        let _ = write!(out, "\n    {parameter}{end}");
    }
    out.push('\n');
}

/// The `struct X` and `union X` the prelude and the declarations name, which
/// the header declares first so that a prototype can name a type the
/// includes do not define, with file scope.
fn tags(api: &Api) -> BTreeSet<String> {
    let mut texts = Vec::from_iter(api.prelude.as_deref());
    for export in &api.exports {
        match &export.kind {
            ExportKind::Function(prototype) => {
                texts.push(prototype.returns.as_str());
                texts.extend(prototype.params.iter().map(|p| p.declaration.as_str()));
            }
            ExportKind::Variable(Some(object)) => texts.push(object),
            ExportKind::Variable(None) | ExportKind::Unknown => {}
        }
    }
    let mut tags = BTreeSet::new();
    for text in texts {
        let tokens = tokens(text);
        for pair in tokens.windows(2) {
            if matches!(pair[0], "struct" | "union")
                && pair[1].starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            {
                tags.insert(format!("{} {}", pair[0], pair[1]));
            }
        }
    }
    tags
}
