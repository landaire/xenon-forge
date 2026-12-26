"""Expansion packages: signed code that a running console adds to its kernel and
its hypervisor.

A package has a kernel section, a hypervisor section or both. A title installs
it with `ExExpansionInstall` and calls the kernel section with
`ExExpansionCall`. The kernel section calls the hypervisor section with the
system call `HvxExpansionCall`. An installed package stays until the console
restarts, and at most four fit.

The hypervisor checks the signature. xexpansion signs with the development
key, which the hypervisor of neither a retail console nor a development kit
accepts as it is: it needs a patch or a replacement that does.
"""

load("@prelude//decls:toolchains_common.bzl", "toolchains_common")
load("@prelude//python_bootstrap:python_bootstrap.bzl", "PythonBootstrapToolchainInfo")
load(":acceleration_tools.bzl", "has_acceleration_tools")
load(":custom_toolchain.bzl", "Xbox360ClangInfo")
load(":platforms.bzl", "xbox360_core_transition")
load(":xex.bzl", "Xbox360CLibraryInfo")

# The package of the files of this rule.
_PACKAGE = "xbox360//buck"

# `target_compatible_with` of targets that depend on a package, such as the
# title that installs it: Buck2 fails, rather than skips, a target with an
# incompatible dependency.
EXPANSION_COMPATIBLE_WITH = [] if has_acceleration_tools() else ["prelude//:none"]

# One piece: first the code, because the console enters it at its start, then
# the constants, whatever their sections are called. `*.o` leaves out the
# linker's own sections. Unwind tables are of no use on the console.
_SECTIONS = [
    "SECTIONS",
    "{",
    "  . = 0;",
    "  .text : {",
    "    INPUT_SECTION_FLAGS(SHF_EXECINSTR) *.o(*)",
    "    INPUT_SECTION_FLAGS(SHF_ALLOC) *.o(*)",
    "  }",
    "  /DISCARD/ : { *(.eh_frame) }",
    "}",
    "",
]

def _section(ctx: AnalysisContext, kind: str, src: Artifact) -> (Artifact, Artifact):
    """The code of the assembly source `src`, and the output of a link that
    fails when the code holds an address of its own."""
    if src.extension.lower() != ".s":
        fail("{}_src: {} is not an assembly source (.S or .s)".format(kind, src.short_path))

    # Alone in a directory, so that an undeclared header next to the source
    # is not found.
    staged = ctx.actions.symlinked_dir("src-" + kind, {src.basename: src})
    includes = [include for dep in ctx.attrs.deps for include in dep[Xbox360CLibraryInfo].includes]
    obj = ctx.actions.declare_output(kind + ".o")
    ctx.actions.run(
        cmd_args(
            ctx.attrs._clang[RunInfo],
            # The hypervisor runs in 64-bit mode; the kernel's 32-bit code
            # uses the same instructions.
            "--target=powerpc64-unknown-linux-gnu",
            "-mbig-endian",
            "-nostdinc",
            ctx.attrs.compiler_flags,
            [cmd_args(include, format = "-I{}") for include in includes],
            "-c",
            "-x",
            "assembler-with-cpp",
            staged.project(src.basename),
            "-o",
            obj.as_output(),
        ),
        category = "expansion_compile",
        identifier = kind,
    )

    script = ctx.actions.write(kind + ".ld", _SECTIONS)
    link = cmd_args(
        ctx.attrs._clang[Xbox360ClangInfo].linker,
        "-flavor",
        "gnu",
        "-m",
        "elf64ppc",
        "-e",
        "0",
        "--build-id=none",
        "-T",
        script,
        obj,
    )
    code = ctx.actions.declare_output(kind + ".bin")
    ctx.actions.run(
        cmd_args(link, "--oformat=binary", "-o", code.as_output()),
        category = "expansion_link",
        identifier = kind,
    )

    # The console decides where the code goes and relocates nothing. A
    # position-independent link lists every address that would have to change,
    # which the check then refuses.
    linked = ctx.actions.declare_output(kind + ".elf")
    ctx.actions.run(
        cmd_args(link, "-pie", "--no-dynamic-linker", "-z", "notext", "-o", linked.as_output()),
        category = "expansion_link_pie",
        identifier = kind,
    )
    check = ctx.actions.declare_output(kind + "-checked")
    ctx.actions.run(
        cmd_args(
            ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
            ctx.attrs._check_expansion,
            linked,
            check.as_output(),
        ),
        category = "expansion_check",
        identifier = kind,
    )
    return code, check

def _xbox360_expansion_impl(ctx: AnalysisContext) -> list[Provider]:
    sources = {"hv": ctx.attrs.hv_src, "kernel": ctx.attrs.kernel_src}
    sources = {kind: src for kind, src in sources.items() if src}
    if not sources:
        fail("an expansion needs kernel_src, hv_src or both")

    package = ctx.actions.declare_output(ctx.attrs.out or ctx.label.name + ".hxpc")
    command = cmd_args(
        ctx.attrs._xexpansion[RunInfo],
        "build",
        "--id",
        str(ctx.attrs.expansion_id),
        "--minimum-build",
        str(ctx.attrs.minimum_build),
        "--maximum-build",
        str(ctx.attrs.maximum_build),
        "--output",
        package.as_output(),
    )
    if ctx.attrs.kernel_data_size:
        command.add("--kernel-data-size", str(ctx.attrs.kernel_data_size))
    sub_targets = {}
    for kind, src in sources.items():
        code, check = _section(ctx, kind, src)
        # The package exists only if the check passes.
        command.add("--{}-code".format(kind), code, cmd_args(hidden = check))
        sub_targets[kind] = [DefaultInfo(default_output = code)]
    ctx.actions.run(command, category = "expansion_pack")
    return [DefaultInfo(default_output = package, sub_targets = sub_targets)]

_xbox360_expansion = rule(
    impl = _xbox360_expansion_impl,
    cfg = xbox360_core_transition,
    attrs = {
        "compiler_flags": attrs.list(attrs.string(), default = []),
        # `xbox360_c_library` targets, whose headers the sources include.
        "deps": attrs.list(attrs.dep(providers = [Xbox360CLibraryInfo]), default = []),
        # The number that callers name the package by. Zero and the numbers
        # of the kernel's own packages are refused.
        "expansion_id": attrs.int(),
        "hv_src": attrs.option(attrs.source(), default = None),
        # Bytes of data, zero at the install, that belong to the kernel
        # section, which gets their address in r3. At most 0x1000.
        "kernel_data_size": attrs.int(default = 0),
        "kernel_src": attrs.option(attrs.source(), default = None),
        # The first build that the package does not install on; 0 for none.
        "maximum_build": attrs.int(default = 0),
        # The first build that the package installs on; 0 for every build.
        "minimum_build": attrs.int(default = 0),
        "out": attrs.option(attrs.string(), default = None),
        "_check_expansion": attrs.source(default = _PACKAGE + ":check_expansion.py"),
        "_clang": attrs.toolchain_dep(providers = [RunInfo, Xbox360ClangInfo], default = "toolchains//:clang"),
        "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
        "_xexpansion": attrs.exec_dep(providers = [RunInfo], default = "xbox360//buck:xexpansion"),
    },
)

def xbox360_expansion(name: str, target_compatible_with: list[str] = [], **kwargs):
    """An expansion package (HXPC), signed with the development key.

    `kernel_src` and `hv_src` are assembly sources (.S or .s, both
    preprocessed); each section is entered at its first instruction. The code
    runs wherever the console copies it, so it must be position independent,
    and it has constants but no data. `[kernel]` and `[hv]` are the code of the
    sections. `deps` gives the sources headers, nothing else. Other attributes
    are described above. Buck2 skips the target on hosts without xexpansion;
    give the targets that depend on it `EXPANSION_COMPATIBLE_WITH`.
    """
    _xbox360_expansion(
        name = name,
        target_compatible_with = target_compatible_with + EXPANSION_COMPATIBLE_WITH,
        **kwargs
    )
