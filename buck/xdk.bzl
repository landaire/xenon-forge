"""The compiler and linker of an installed Xbox 360 SDK, for `compiler = "xdk"`
(xex.bzl).

The settings in `[xbox360]` of .buckconfig.local:

- `xdk_root`: the directory of the installed SDK, with bin/win32, include/xbox
  and lib/xbox. Without it, the targets that need the SDK are incompatible.
- `xdk_root_sha256`: the digest of the files that builds use. A build without
  it fails and prints it.
- `wine` and `wineprefix`: the Wine program and its prefix on hosts other than
  Windows, by default `wine` on PATH and Wine's own default.
"""

load("@prelude//decls:toolchains_common.bzl", "toolchains_common")
load("@prelude//python_bootstrap:python_bootstrap.bzl", "PythonBootstrapToolchainInfo")

XdkInfo = provider(fields = {
    # The copy of the SDK.
    "directory": provider_field(Artifact),
    # Runs the tools of the SDK (run_xdk.py).
    "runner": provider_field(cmd_args),
})

# The package of the files of this rule.
_PACKAGE = "xbox360//buck"

_ROOT = read_root_config("xbox360", "xdk_root") or None

# The constraint that a target which needs the SDK is incompatible by. Buck2
# prints its name.
_IS_SET = "xbox360.xdk_root-is-set-in-.buckconfig.local"

# `target_compatible_with` of targets that need the SDK. A module with
# `compiler = "xdk"` has it. A target that depends on such a module needs it
# too: Buck2 fails, rather than skips, a target with an incompatible dependency.
XDK_COMPATIBLE_WITH = [] if _ROOT else ["{}:{}".format(_PACKAGE, _IS_SET)]

# Arguments of `ctx.actions.run` for every action whose output has something of
# the SDK in it. Wine and its prefix are no inputs that Buck2 knows, and the
# SDK is not ours to share: neither a remote host nor a shared cache gets it.
XDK_ACTION = {
    "allow_cache_upload": False,
    "local_only": True,
}

XDK_ATTRS = {
    "_xdk": attrs.exec_dep(providers = [XdkInfo], default = _PACKAGE + ":xdk"),
}

def _xdk_impl(ctx: AnalysisContext) -> list[Provider]:
    python = ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter
    directory = ctx.actions.declare_output("xdk", dir = True)
    ctx.actions.run(
        cmd_args(
            python,
            ctx.attrs._import_xdk,
            ["--sha256", ctx.attrs.sha256] if ctx.attrs.sha256 else [],
            ctx.attrs.root,
            directory.as_output(),
        ),
        category = "import_xdk",
        **XDK_ACTION
    )
    return [
        DefaultInfo(default_output = directory),
        XdkInfo(
            directory = directory,
            runner = cmd_args(
                python,
                ctx.attrs._run_xdk,
                ["--wine", ctx.attrs.wine] if ctx.attrs.wine else [],
                ["--wineprefix", ctx.attrs.wineprefix] if ctx.attrs.wineprefix else [],
                "--xdk",
                directory,
            ),
        ),
    ]

_xdk = rule(
    impl = _xdk_impl,
    attrs = {
        "root": attrs.string(),
        "sha256": attrs.option(attrs.string(), default = None),
        "wine": attrs.option(attrs.string(), default = None),
        "wineprefix": attrs.option(attrs.string(), default = None),
        "_import_xdk": attrs.source(default = _PACKAGE + ":import_xdk.py"),
        "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
        "_run_xdk": attrs.source(default = _PACKAGE + ":run_xdk.py"),
    },
)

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

_scripts_test = rule(
    impl = _scripts_test_impl,
    attrs = {
        "srcs": attrs.list(attrs.source()),
        "test": attrs.source(),
        "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
    },
)

def xdk(name: str):
    """The SDK of the settings, the constraint for targets that need it, and
    the test of the scripts, which needs none."""
    _scripts_test(
        name = name + "-scripts-test",
        srcs = ["import_xdk.py", "run_xdk.py"],
        test = "xdk_scripts_test.py",
    )
    native.constraint_setting(name = _IS_SET + "-setting")
    native.constraint_value(
        name = _IS_SET,
        constraint_setting = ":{}-setting".format(_IS_SET),
        visibility = ["PUBLIC"],
    )
    _xdk(
        name = name,
        root = _ROOT or "",
        sha256 = read_root_config("xbox360", "xdk_root_sha256") or None,
        target_compatible_with = XDK_COMPATIBLE_WITH,
        visibility = ["PUBLIC"],
        # Windows runs the tools itself.
        wine = None if host_info().os.is_windows else read_root_config("xbox360", "wine") or None,
        wineprefix = None if host_info().os.is_windows else read_root_config("xbox360", "wineprefix") or None,
    )

def xdk_c_flags():
    """cl.exe flags of the build mode. The debug formats of cl.exe are not
    supported."""
    return select({
        "DEFAULT": ["/Od"],
        "xbox360//platforms:mode[release-no-symbols]": ["/O2", "/DNDEBUG"],
        "xbox360//platforms:mode[release]": ["/O2", "/DNDEBUG"],
    })

def xdk_module(
        ctx: AnalysisContext,
        srcs: list[Artifact],
        headers: list[Artifact],
        compiler_flags: list,
        linker_flags: list[str],
        libraries: list[str],
        dll: bool) -> (Artifact, Artifact):
    """Compiles and links `srcs`. Returns the PE file of the linker, with its
    base relocations, and the XEX that ImageXex makes of it, which has the
    default address and metadata of ImageXex."""
    xdk = ctx.attrs._xdk[XdkInfo]
    include = cmd_args(xdk.directory.project("include/xbox"), format = "/I{}")
    objects = []
    for index, src in enumerate(srcs):
        name = "{}-{}".format(index, src.short_path)
        obj = ctx.actions.declare_output("objects", name + ".obj")
        ctx.actions.run(
            cmd_args(
                xdk.runner,
                "compile",
                "/nologo",
                "/c",
                "/MT",
                # The headers expect it.
                "/D_XBOX",
                include,
                compiler_flags,
                cmd_args(obj.as_output(), format = "/Fo{}"),
                src,
                # Included from the directory of `src`.
                hidden = headers,
            ),
            category = "xdk_compile",
            identifier = name,
            **XDK_ACTION
        )
        objects.append(obj)

    pe = ctx.actions.declare_output("module.exe")
    xex = ctx.actions.declare_output("imagexex.xex")
    ctx.actions.run(
        cmd_args(
            xdk.runner,
            "link",
            pe.as_output(),
            xex.as_output(),
            "/nologo",
            # The same inputs give the same output.
            "/Brepro",
            "/PDBALTPATH:%_PDB%",
            "/MACHINE:PPCBE",
            # A PE file; ImageXex runs on its own.
            "/XEX:NO",
            ["/DLL"] if dll else [],
            cmd_args(xdk.directory.project("lib/xbox"), format = "/LIBPATH:{}"),
            linker_flags,
            objects,
            libraries,
        ),
        category = "xdk_link",
        **XDK_ACTION
    )
    return pe, xex
