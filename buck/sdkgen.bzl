"""Tests of the imports that xbox360-sdkgen and xbox360-bindgen generate."""

load("@prelude//decls:toolchains_common.bzl", "toolchains_common")
load("@prelude//python_bootstrap:python_bootstrap.bzl", "PythonBootstrapToolchainInfo")

def _bindgen_command(ctx: AnalysisContext, check: bool) -> cmd_args:
    return cmd_args(
        ctx.attrs._bindgen[RunInfo],
        "--check" if check else [],
        "--libclang",
        ctx.attrs._libclang[DefaultInfo].default_outputs[0],
        ctx.attrs.bindgen_arguments,
    )

_BINDGEN_ATTRS = {
    "bindgen_arguments": attrs.list(attrs.string()),
    "_bindgen": attrs.exec_dep(default = "//src/tools/xbox360-bindgen:xbox360-bindgen", providers = [RunInfo]),
    "_libclang": attrs.exec_dep(default = "//third-party/libclang:libclang"),
}

def _generated_check_test_impl(ctx: AnalysisContext) -> list[Provider]:
    command = cmd_args(
        ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
        ctx.attrs._run_all,
        ctx.attrs._sdkgen[RunInfo],
        "--check",
        ctx.attrs.sdkgen_arguments,
        "--",
        _bindgen_command(ctx, check = True),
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
# descriptions, which the test reads. xbox360-bindgen loads the pinned
# libclang of //third-party/libclang.
generated_check_test = rule(
    impl = _generated_check_test_impl,
    attrs = _BINDGEN_ATTRS | {
        "sdkgen_arguments": attrs.list(attrs.string()),
        "srcs": attrs.list(attrs.source(), default = []),
        "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
        "_run_all": attrs.source(default = "xbox360//buck:run_all.py"),
        "_sdkgen": attrs.exec_dep(default = "//src/crates/xbox360-sdkgen:xbox360-sdkgen", providers = [RunInfo]),
    },
)

def _bindgen_run_impl(ctx: AnalysisContext) -> list[Provider]:
    return [DefaultInfo(), RunInfo(args = _bindgen_command(ctx, check = False))]

# `buck2 run` from the project root runs xbox360-bindgen with
# `bindgen_arguments` and the pinned libclang of //third-party/libclang.
bindgen_run = rule(
    impl = _bindgen_run_impl,
    attrs = _BINDGEN_ATTRS,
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
