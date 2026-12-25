"""A test for the examples of this repository that build one file in two ways."""

load("@prelude//decls:toolchains_common.bzl", "toolchains_common")
load("@prelude//python_bootstrap:python_bootstrap.bzl", "PythonBootstrapToolchainInfo")

def _identical_files_test_impl(ctx: AnalysisContext) -> list[Provider]:
    return [
        DefaultInfo(),
        ExternalRunnerTestInfo(
            type = "custom",
            command = [
                ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
                ctx.attrs._compare_files,
                ctx.attrs.expected,
                ctx.attrs.actual,
            ],
        ),
    ]

# Passes when the files `expected` and `actual` hold the same bytes.
identical_files_test = rule(
    impl = _identical_files_test_impl,
    attrs = {
        "actual": attrs.source(),
        "expected": attrs.source(),
        "_compare_files": attrs.source(default = "//buck:compare_files.py"),
        "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
    },
)
