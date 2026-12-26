"""The compiler-comparison kernels as the compiler of the Xbox 360 SDK builds
them. Its output is not in the repository: it is made here on a host that sets
`[xbox360] xdk_root`."""

load("@prelude//decls:toolchains_common.bzl", "toolchains_common")
load("@prelude//python_bootstrap:python_bootstrap.bzl", "PythonBootstrapToolchainInfo")
load("//buck:xdk.bzl", "XDK_ACTION", "XDK_ATTRS", "XDK_COMPATIBLE_WITH", "XdkInfo")

def _sdk_kernels_impl(ctx: AnalysisContext) -> list[Provider]:
    python = ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter
    obj = ctx.actions.declare_output("kernels.obj")
    ctx.actions.run(
        cmd_args(
            ctx.attrs._xdk[XdkInfo].runner,
            "compile",
            "/nologo",
            "/c",
            "/O2",
            cmd_args(obj.as_output(), format = "/Fo{}"),
            ctx.attrs.src,
        ),
        category = "xdk_compile",
        **XDK_ACTION
    )
    assembly = ctx.actions.declare_output("msvc_kernels.s")
    ctx.actions.run(
        cmd_args(python, ctx.attrs.convert, obj, "-o", assembly.as_output(), "--prefix", "msvc_"),
        category = "coff2gas",
        **XDK_ACTION
    )
    return [DefaultInfo(default_output = assembly)]

sdk_kernels = rule(
    impl = _sdk_kernels_impl,
    attrs = XDK_ATTRS | {
        "convert": attrs.source(),
        "src": attrs.source(),
        "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
    },
)

# Only on the execution platforms without a shared cache. The linked title has
# output of the SDK compiler in it, and the prelude cannot keep one
# `rust_binary` out of the cache: it treats `allow_cache_upload = False` as no
# preference, which `[buck2] default_allow_cache_upload` then decides.
HAS_SDK = not XDK_COMPATIBLE_WITH and read_root_config("build", "execution_platforms") == "xbox360//platforms:execution"
