"""A test of the Python scripts that build rules run."""

load("@prelude//decls:toolchains_common.bzl", "toolchains_common")
load("@prelude//python_bootstrap:python_bootstrap.bzl", "PythonBootstrapToolchainInfo")

def _scripts_test_impl(ctx: AnalysisContext) -> list[Provider]:
    # Copies, because Python looks for modules beside the file that a
    # symbolic link names.
    scripts = ctx.actions.copied_dir("scripts", {src.short_path: src for src in ctx.attrs.srcs + [ctx.attrs.test]})
    return [
        DefaultInfo(default_output = scripts),
        ExternalRunnerTestInfo(
            type = "custom",
            command = [
                ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
                cmd_args(scripts.project(ctx.attrs.test.short_path), hidden = scripts),
            ],
        ),
    ]

# Runs `test`, a unittest program that imports the scripts `srcs`.
scripts_test = rule(
    impl = _scripts_test_impl,
    attrs = {
        "srcs": attrs.list(attrs.source()),
        "test": attrs.source(),
        "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
    },
)
