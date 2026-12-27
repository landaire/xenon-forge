"""A test for the pages of a module's image."""

load("@prelude//decls:toolchains_common.bzl", "toolchains_common")
load("@prelude//python_bootstrap:python_bootstrap.bzl", "PythonBootstrapToolchainInfo")

def _image_pages_test_impl(ctx: AnalysisContext) -> list[Provider]:
    return [
        DefaultInfo(),
        ExternalRunnerTestInfo(
            type = "custom",
            command = [
                ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
                ctx.attrs._check_image_pages,
                ctx.attrs.xex,
            ] + ctx.attrs.pages,
        ),
    ]

# Passes when the image of `xex` has exactly the pages `pages`: "code", "data"
# or "read-only".
image_pages_test = rule(
    impl = _image_pages_test_impl,
    attrs = {
        "pages": attrs.list(attrs.string()),
        "xex": attrs.source(),
        "_check_image_pages": attrs.source(default = "//buck:check_image_pages.py"),
        "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
    },
)
