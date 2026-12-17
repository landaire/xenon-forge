"""Tests of the imports that xbox360-sdkgen and xbox360-bindgen generate."""

load("@prelude//decls:toolchains_common.bzl", "toolchains_common")
load("@prelude//python_bootstrap:python_bootstrap.bzl", "PythonBootstrapToolchainInfo")

def _generated_check_test_impl(ctx: AnalysisContext) -> list[Provider]:
    command = cmd_args(
        ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
        ctx.attrs._run_all,
        ctx.attrs._sdkgen[RunInfo],
        "--check",
        ctx.attrs.sdkgen_arguments,
        "--",
        ctx.attrs._bindgen[RunInfo],
        "--check",
        ctx.attrs.bindgen_arguments,
        hidden = ctx.attrs.srcs,
    )
    return [
        DefaultInfo(),
        RunInfo(args = command),
        ExternalRunnerTestInfo(
            type = "custom",
            command = [command],
            run_from_project_root = True,
            use_project_relative_paths = True,
        ),
    ]

# Runs xbox360-sdkgen with `--check` and `sdkgen_arguments`, then
# xbox360-bindgen with `--check` and `bindgen_arguments`, paths relative to
# the project root, so that the test fails when a checked-in output differs
# from what its API descriptions and headers give. `srcs` are the
# descriptions, which the test reads. xbox360-bindgen loads libclang from
# LIBCLANG_PATH or llvm-config on PATH.
generated_check_test = rule(
    impl = _generated_check_test_impl,
    attrs = {
        "bindgen_arguments": attrs.list(attrs.string()),
        "sdkgen_arguments": attrs.list(attrs.string()),
        "srcs": attrs.list(attrs.source(), default = []),
        "_bindgen": attrs.exec_dep(default = "//src/tools/xbox360-bindgen:xbox360-bindgen", providers = [RunInfo]),
        "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
        "_run_all": attrs.source(default = "xbox360//buck:run_all.py"),
        "_sdkgen": attrs.exec_dep(default = "//src/crates/xbox360-sdkgen:xbox360-sdkgen", providers = [RunInfo]),
    },
)

def _xex_imports_test_impl(ctx: AnalysisContext) -> list[Provider]:
    command = cmd_args(
        ctx.attrs._xex_link[RunInfo],
        "imports",
        ctx.attrs.xex[DefaultInfo].default_outputs[0],
        [cmd_args("--expect", line) for line in ctx.attrs.expect],
    )
    return [
        DefaultInfo(),
        RunInfo(args = command),
        ExternalRunnerTestInfo(
            type = "custom",
            command = [command],
        ),
    ]

# Fails unless the imports of `xex` are exactly the lines of `expect`,
# `<library> <ordinal> function|variable` as `xex-link imports` prints them.
xex_imports_test = rule(
    impl = _xex_imports_test_impl,
    attrs = {
        "expect": attrs.list(attrs.string()),
        "xex": attrs.dep(),
        "_xex_link": attrs.exec_dep(default = "//src/crates/xex-link:xex-link", providers = [RunInfo]),
    },
)
