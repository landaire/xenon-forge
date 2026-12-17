use std::collections::BTreeMap;
use std::path::Path;

use crate::api::Api;
use crate::api::Description;
use crate::api::merge_types;
use crate::guard;
use crate::header::header;
use crate::imports;
use crate::rust::rust;
use crate::thunks;
use crate::without_base;

const KERNEL: &str = r#"
library = "xboxkrnl"
includes = ["xbox360/xboxkrnl.h"]
prelude = """
typedef ULONG FOO_KIND;
"""

[types]
FOO_KIND = "u32"

[[export]]
ordinal = 0x0C7
name = "MmSetAddressProtect"
doc = "Sets the page protection of a range."
returns = "VOID"
params = ["PVOID BaseAddress", "ULONG NumberOfBytes", "ULONG NewProtect"]

[[export]]
ordinal = 0x1A
name = "KeDelayExecutionThread"
doc = """
Waits for Interval.
Returns a status."""
returns = "NTSTATUS"
params = ["KPROCESSOR_MODE WaitMode", "BOOLEAN Alertable", "LONGLONG Interval"]

[[export]]
ordinal = 0x52
name = "KeBugCheck"
returns = "VOID"
params = ["ULONG BugCheckCode"]
noreturn = true

[[export]]
ordinal = 0x03
name = "DbgPrint"
returns = "ULONG"
params = ["const char *Format"]
variadic = true

[[export]]
ordinal = 0x10
name = "FooQuery"
returns = "struct _FOO_RESULT *"
params = ["FOO_KIND Kind", "VOID (*Routine)(PVOID Context)", "UCHAR Table[4]", "ULONG type"]

[[export]]
ordinal = 0x156
name = "XboxHardwareInfo"
doc = "The hardware of the console."
variable = "XBOX_HARDWARE_INFO"

[[export]]
ordinal = 0x1AE
name = "ExLoadedCommandLine"
variable = "CHAR[EX_LOADED_COMMAND_LINE_SIZE]"

[[export]]
ordinal = 0x2CE
name = "KeUnknownTable"
variable = "void"

[[export]]
ordinal = 0x2CD
name = "XeKeysReserved666"

[[export]]
ordinal = 0x2D0
name = "EtxLog"
returns = "VOID"
params = ["LONGLONG Id", "const char *Format"]
variadic = true
ppc64_only = true
"#;

const TYPES: &str = r#"
[types]
VOID = "void"
ULONG = "u32"
UCHAR = "u8"
BOOLEAN = "u8"
NTSTATUS = "i32"
KPROCESSOR_MODE = "i8"
LONGLONG = "i64"
PVOID = "ptr"
"#;

fn api(text: &str, base_types: &[&str]) -> Api {
    let description: Description = toml::from_str(text).unwrap();
    let files =
        base_types.iter().map(|text| toml::from_str::<crate::api::Types>(text).unwrap().types).collect::<Vec<_>>();
    let types = merge_types(files.iter().chain([&description.types])).unwrap();
    Api::new(description, &types).unwrap()
}

#[test]
fn generates_header_thunks_and_rust() {
    let apis = [api(KERNEL, &[TYPES])];
    let guard = guard(Path::new("include/xbox360/xboxkrnl/exports.h"));
    assert_eq!(guard, "XBOX360_API_XBOXKRNL_EXPORTS_H");
    insta::assert_snapshot!("header", header(&apis[0], "test", &guard));
    let scanned = imports(&apis).unwrap();
    insta::assert_snapshot!("ppc64", thunks::ppc64(&scanned, "test", None));
    insta::assert_snapshot!("ppc32", thunks::ppc32(&scanned, "test", None).unwrap());
    insta::assert_snapshot!("rust", rust(&apis, "test", "::xbox360_sys"));
}

#[test]
fn ppc32_fails_for_a_function_its_thunk_cannot_pass() {
    let text = KERNEL.replace("variadic = true\nppc64_only = true\n", "variadic = true\n");
    let scanned = imports(&[api(&text, &[TYPES])]).unwrap();
    let error = thunks::ppc32(&scanned, "test", None).unwrap_err();
    assert!(error.starts_with("EtxLog: "), "{error}");
}

#[test]
fn additive_api_leaves_out_what_the_base_declares() {
    let base = api(KERNEL, &[TYPES]);
    let mut added = [api(
        r#"
library = "xboxkrnl"

[[export]]
ordinal = 0x0C7
name = "MmSetAddressProtect"
returns = "VOID"
params = []

[[export]]
ordinal = 0x2CD
name = "XeKeysReserved666"
returns = "VOID"
params = []

[[export]]
ordinal = 0x300
name = "XeNewExport"
returns = "VOID"
params = []
"#,
        &[TYPES],
    )];
    without_base(&mut added, std::slice::from_ref(&base)).unwrap();
    let names = added[0].exports.iter().map(|export| export.name.as_str()).collect::<Vec<_>>();
    assert_eq!(names, ["XeKeysReserved666", "XeNewExport"]);

    let mut renamed = [api("library = \"xboxkrnl\"\n[[export]]\nordinal = 0x301\nname = \"KeBugCheck\"\n", &[])];
    assert!(without_base(&mut renamed, std::slice::from_ref(&base)).is_err());
}

#[test]
fn rejects_invalid_descriptions() {
    let types = BTreeMap::new();
    for text in [
        "library = \"xboxkrnl\"\n[[export]]\nordinal = 1\nname = \"A\"\n[[export]]\nordinal = 1\nname = \"B\"\n",
        "library = \"xboxkrnl\"\n[[export]]\nordinal = 1\nname = \"A\"\n[[export]]\nordinal = 2\nname = \"A\"\n",
        "library = \"xboxkrnl\"\n[[export]]\nordinal = 0\nname = \"A\"\n",
        "library = \"nope\"\n",
        "library = \"xam\"\n[[export]]\nordinal = 1\nname = \"A\"\nreturns = \"MYSTERY\"\nparams = []\n",
        "library = \"xam\"\n[[export]]\nordinal = 1\nname = \"A\"\nreturns = \"void\"\nvariable = \"int\"\n",
        "library = \"xam\"\n[[export]]\nordinal = 1\nname = \"A\"\nnoreturn = true\n",
        "library = \"xam\"\n[[export]]\nordinal = 1\nname = \"A\"\nvariable = \"int\"\nppc64_only = true\n",
    ] {
        let description: Description = toml::from_str(text).unwrap();
        assert!(Api::new(description, &types).is_err(), "{text}");
    }
}
