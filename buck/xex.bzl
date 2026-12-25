"""Xbox 360 modules: Rust, C or C++ linked into a XEX by xex-link.

A title, a title DLL and a system module are the same file format. Its module
flags decide which one it is, and so where the loader puts it. There is a rule
for each:

- `xbox360_title`: a game or application.
- `xbox360_title_dll`: a DLL that a title loads into its process.
- `xbox360_system_module`: a module in the system process, which stays loaded
  when a title ends.

They take the same attributes (`_module`). With `crate_root` a module is a Rust
crate, otherwise C, C++ and assembly.

`xex_core`, `xex_std` and `xex_std_system` convert the image of any
executable rule.

`xbox360_executable_core`, `xbox360_executable_std` and
`xbox360_executable_std_system` compile a binary crate as one fat LTO code
generation unit, and rustc writes that unit as assembly along with the image
it links. The prelude's `rust_binary` has
no such output: its `[asm]` subtarget compiles without linking, which
skips LTO. `xex_from_assembly` turns that assembly into a XEX. With
`rewrite`, xbox360-asm-rewrite replaces the callee-saved register saves
and restores in prologues and epilogues with calls to shared helper
routines, and an audit of the linked image's disassembly fails the build
if a rewritable sequence remains. rustc assembles the result with the
integrated assembler of its LLVM, and rust-lld links it with the code that
LTO leaves out (compiler_builtins). The link mirrors the one rustc runs;
the build fails if the mirror, applied to the object rustc linked, does
not give rustc's image.

C and C++ compile with clang, or with the compiler of an installed Xbox 360 SDK
(xdk.bzl).

Every rule fails the build if the image holds a reservation that the
kernel loader reports as unprotected.

Every rule is runnable: `buck2 run` uploads the XEX through xeedee and
launches it. `[debug]` uploads it, starts openxbdm-kd, launches the title,
and opens GDB. `[debug-server]` leaves the GDB server waiting for an
external debugger, and `[vscode]` emits a ready-to-open VS Code workspace.
`[elf]` is the image with symbols and debug information, which xex-link
leaves out of the XEX. `[gdb]` and `[lldb]` are command files that load it
into a debugger.

With `relocatable`, the XEX also holds the fields that change with its load
address, and `xex_rebase` moves it to another address without its sources.

`xbox360_devkit_test` runs a title on the development kit as a test, and
`xbox360_devkit` is the local resource that hands the kit to one such test
at a time.
"""

load("@prelude//decls:toolchains_common.bzl", "toolchains_common")
load("@prelude//linking:link_info.bzl", "LinkStrategy")
load("@prelude//python_bootstrap:python_bootstrap.bzl", "PythonBootstrapToolchainInfo")
load("@prelude//rust:build_params.bzl", "MetadataKind")
load("@prelude//rust:link_info.bzl", "RustLinkInfo", "RustProcMacroInfo", "RustProcMacroPlugin", "get_available_proc_macros")
load("@prelude//rust:rust_toolchain.bzl", "RustToolchainInfo")
load(":custom_toolchain.bzl", "Xbox360ClangInfo")
load(":flags.bzl", "xbox360_c_flags")
load(":platforms.bzl", "xbox360_core_transition", "xbox360_std_system_transition", "xbox360_std_transition")
load(":xdk.bzl", "XDK_ACTION", "XDK_ATTRS", "XDK_COMPATIBLE_WITH", "xdk_c_flags", "xdk_module")

Xbox360ExecutableInfo = provider(fields = {
    # The LTO code generation unit as assembly.
    "assembly": provider_field(Artifact),
    # The `compiler_builtins` rlib, which LTO leaves out.
    "compiler_builtins": provider_field(Artifact),
    # The image rustc links.
    "image": provider_field(Artifact),
    "link_script": provider_field(Artifact),
    # The LTO code generation unit as the object rustc links.
    "object": provider_field(Artifact),
})

_TOOL_ATTRS = {
    "_asm_rewrite": attrs.exec_dep(
        providers = [RunInfo],
        default = "xbox360//src/crates/xbox360-asm-rewrite:xbox360-asm-rewrite",
    ),
    "_console_kd_target": attrs.string(default = read_root_config("xbox360", "console_kd_target") or ""),
    "_console_xbdm": attrs.string(default = read_root_config("xbox360", "console_xbdm") or ""),
    "_deploy_directory": attrs.string(default = read_root_config("xbox360", "deploy_directory") or ""),
    "_debug_registers": attrs.string(default = select({
        "//platforms:xbox-ppc64-ilp32": "ilp32",
        "DEFAULT": "32",
    })),
    "_gdb_listen": attrs.string(default = read_root_config("xbox360", "gdb_listen") or "127.0.0.1:2159"),
    "_gdb_tool": attrs.string(default = read_root_config("xbox360", "gdb_tool") or "gdb"),
    "_kd_tool": attrs.string(default = read_root_config("xbox360", "kd_tool") or ""),
    # The downloaded tools; without RunInfo on a host that the release has
    # no archive for (buck/openxbdm_tools.bzl).
    "_kd_tool_fallback": attrs.exec_dep(default = "xbox360//buck:openxbdm-kd"),
    "_python_bootstrap_toolchain": toolchains_common.python_bootstrap(),
    "_run_title": attrs.source(default = "xbox360//buck:run_title.py"),
    "_write_stdout": attrs.source(default = "xbox360//buck:write_stdout.py"),
    "_write_vscode_workspace": attrs.source(default = "xbox360//buck:write_vscode_workspace.py"),
    "_xbdm_tool": attrs.string(default = read_root_config("xbox360", "xbdm_tool") or ""),
    "_xbdm_tool_fallback": attrs.exec_dep(default = "xbox360//buck:xeedee"),
    "_xex_link": attrs.exec_dep(providers = [RunInfo], default = "xbox360//src/crates/xex-link:xex-link"),
}

def _run_title_command(
        ctx: AnalysisContext,
        xex: Artifact,
        debug_mode: str | None = None,
        gdb_commands: Artifact | None = None,
        test: cmd_args | None = None) -> cmd_args:
    command = cmd_args(
        ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
        ctx.attrs._run_title,
        "--gdb",
        ctx.attrs._gdb_tool,
        "--listen",
        ctx.attrs._gdb_listen,
        "--registers",
        ctx.attrs._debug_registers,
    )
    xbdm_tool_fallback = ctx.attrs._xbdm_tool_fallback.get(RunInfo)
    if xbdm_tool_fallback:
        command.add("--fallback-xbdm-tool", xbdm_tool_fallback)
    kd_tool_fallback = ctx.attrs._kd_tool_fallback.get(RunInfo)
    if kd_tool_fallback:
        command.add("--fallback-kd-tool", kd_tool_fallback)
    if ctx.attrs._xbdm_tool:
        command.add("--xbdm-tool", ctx.attrs._xbdm_tool)
    if ctx.attrs._kd_tool:
        command.add("--kd-tool", ctx.attrs._kd_tool)
    if ctx.attrs._console_xbdm:
        command.add("--host", ctx.attrs._console_xbdm)
    if ctx.attrs._deploy_directory:
        command.add("--directory", ctx.attrs._deploy_directory)
    if ctx.attrs._console_kd_target:
        command.add("--kd-target", ctx.attrs._console_kd_target)
    if debug_mode == "gdb":
        gdb_commands or fail("GDB debugging requires a command file")
        command.add("--debug", "--gdb-commands", gdb_commands)
    elif debug_mode == "server":
        command.add("--debug-server")
    elif debug_mode != None:
        fail("unknown debug mode {}".format(debug_mode))
    if test:
        command.add(test)
    command.add(xex)
    return command

# Files that a XEX embeds as named resources, which the title finds with
# `XexGetModuleSection`.
XexResourcesInfo = provider(fields = {
    # Resource name (1 to 8 bytes) to the file.
    "files": provider_field(dict[str, Artifact]),
})

def _xex_resources_impl(ctx: AnalysisContext) -> list[Provider]:
    return [DefaultInfo(other_outputs = ctx.attrs.files.values()), XexResourcesInfo(files = ctx.attrs.files)]

# Resources for the `resources` of the XEX rules: a map of resource names to
# files or targets.
xex_resources = rule(
    impl = _xex_resources_impl,
    attrs = {"files": attrs.dict(attrs.string(), attrs.source())},
)

def _write_stdout(ctx: AnalysisContext, output: Artifact, command: cmd_args, category: str):
    ctx.actions.run(
        cmd_args(
            ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
            ctx.attrs._write_stdout,
            output.as_output(),
            command,
        ),
        category = category,
    )

def _check_reservations(ctx: AnalysisContext, image: Artifact) -> Artifact:
    reservations = ctx.actions.declare_output("reservations")
    _write_stdout(
        ctx,
        reservations,
        cmd_args(ctx.attrs._asm_rewrite[RunInfo], "reservations", image),
        category = "reservations",
    )
    return reservations

def _xex_link(ctx: AnalysisContext, image: Artifact, checks: list[Artifact], xdk_pe: Artifact | None = None) -> Artifact:
    xex = ctx.actions.declare_output(ctx.attrs.out or ctx.label.name + ".xex")
    cmd = cmd_args(
        ctx.attrs._xex_link[RunInfo],
        ["--xdk-pe", xdk_pe] if xdk_pe else [],
        image,
        xex.as_output(),
        "--kind",
        ctx.attrs.kind,
        # The XEX exists only if the checks pass.
        hidden = checks,
    )
    if ctx.attrs.manifest:
        cmd.add("--manifest", ctx.attrs.manifest)
    if ctx.attrs.relocatable:
        cmd.add("--relocatable")
    if not xdk_pe and ctx.attrs.resources:
        for name, src in ctx.attrs.resources[XexResourcesInfo].files.items():
            cmd.add("--resource", cmd_args(name, "=", src, delimiter = ""))
    ctx.actions.run(cmd, category = "xex_link", **(XDK_ACTION if xdk_pe else {}))
    return xex

def _generated_link_script(ctx: AnalysisContext, manifest: Artifact | None) -> Artifact:
    """The GNU ld script that xex-link derives from `manifest`."""
    script = ctx.actions.declare_output("link.x")
    cmd = cmd_args(ctx.attrs._xex_link[RunInfo], "link-script", script.as_output(), "--kind", ctx.attrs.kind)
    if manifest:
        cmd.add("--manifest", manifest)
    ctx.actions.run(cmd, category = "link_script")
    return script

def _xex_link_script_impl(ctx: AnalysisContext) -> list[Provider]:
    return [DefaultInfo(default_output = _generated_link_script(ctx, ctx.attrs.manifest))]

# What a module is, as xex-link names it.
_KIND = attrs.enum(["title", "title-dll", "system-module"], default = "title")

# The GNU ld script of a module for its xex-link manifest: code one page
# above the load address and each kind of section on its own pages.
xex_link_script = rule(
    impl = _xex_link_script_impl,
    attrs = {
        "kind": _KIND,
        "manifest": attrs.option(attrs.source(), default = None),
        "_xex_link": attrs.exec_dep(providers = [RunInfo], default = "xbox360//src/crates/xex-link:xex-link"),
    },
)

def _run_info(ctx: AnalysisContext, xex: Artifact) -> list[Provider]:
    """What `buck2 run` does with `xex`: it launches a title and loads a system
    module. A title DLL runs only in a title."""
    if ctx.attrs.kind == "title-dll":
        return []
    return [RunInfo(args = _run_title_command(ctx, xex))]

def _debugger_files(
        ctx: AnalysisContext,
        xex: Artifact,
        elf: Artifact,
        library: Dependency | None,
        rust_project: Artifact | None) -> dict[str, list[Provider]]:
    """Debugger artifacts and, for a title, runnable debugger subtargets.

    The command files load `elf` and, with `library`
    (`xbox360//sysroot:library`), find the standard library source. Paths are
    relative to the project root, as are the source paths in the debug
    information, so the debugger runs there. The VS Code workspace links
    `rust_project` for Rust Analyzer when one is present.
    """
    gdb = [cmd_args("file ", elf, delimiter = "")]
    lldb = [cmd_args("target create ", elf, delimiter = "")]
    outputs = [elf]

    if library:
        source = library[DefaultInfo].default_outputs[0]

        # rustc records the library sources under the package of the
        # sysroot crates, without the leading `./` of the remapped prefix.
        recorded = cmd_args(library.label.path, "/library", delimiter = "", replace_regex = ("^\\./", ""))
        gdb.append(cmd_args("set substitute-path ", recorded, " ", source, delimiter = ""))
        lldb.append(cmd_args("settings set target.source-map ", recorded, " ", source, delimiter = ""))
        outputs.append(source)

    files = {}
    gdb_script = None
    for name, lines in [("gdb", gdb), ("lldb", lldb)]:
        script, _ = ctx.actions.write(name + ".commands", cmd_args(lines, "", delimiter = "\n"), allow_args = True)
        files[name] = [DefaultInfo(default_output = script, other_outputs = outputs)]
        if name == "gdb":
            gdb_script = script

    # The debugger stops a title before its entry point.
    if ctx.attrs.kind != "title":
        return files

    files["debug"] = [
        DefaultInfo(default_output = xex, other_outputs = outputs + [gdb_script]),
        RunInfo(args = _run_title_command(ctx, xex, "gdb", gdb_script)),
    ]
    files["debug-server"] = [
        DefaultInfo(default_output = xex, other_outputs = outputs),
        RunInfo(args = _run_title_command(ctx, xex, "server")),
    ]

    workspace = ctx.actions.declare_output(ctx.label.name + ".code-workspace")
    workspace_command = cmd_args(
        ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
        ctx.attrs._write_vscode_workspace,
        "--output",
        workspace.as_output(),
        "--target",
        str(ctx.label.raw_target()),
        "--elf",
        elf,
        "--gdb-commands",
        gdb_script,
        "--gdb",
        ctx.attrs._gdb_tool,
        "--listen",
        ctx.attrs._gdb_listen,
        "--architecture",
        "powerpc:common64" if ctx.attrs._debug_registers == "64" else "powerpc:common",
    )
    if rust_project:
        workspace_command.add("--rust-project", rust_project)
    # The workspace has the path of this checkout in it.
    ctx.actions.run(workspace_command, category = "vscode_workspace", local_only = True, allow_cache_upload = False)
    files["vscode"] = [
        DefaultInfo(default_output = workspace, other_outputs = outputs + [gdb_script]),
    ]
    return files

def _xex_impl(ctx: AnalysisContext) -> list[Provider]:
    elf = ctx.attrs.elf[DefaultInfo].default_outputs[0]
    reservations = _check_reservations(ctx, elf)
    xex = _xex_link(ctx, elf, [reservations])
    return [
        DefaultInfo(default_output = xex, sub_targets = {
            "elf": [DefaultInfo(default_output = elf)],
            "reservations": [DefaultInfo(default_output = reservations)],
        } | _debugger_files(ctx, xex, elf, ctx.attrs._sysroot_library, ctx.attrs.rust_project)),
    ] + _run_info(ctx, xex)

_MODULE_ATTRS = {
    "kind": _KIND,
    # See xex-link's documentation for the format; without one, xex-link's
    # defaults apply.
    "manifest": attrs.option(attrs.source(), default = None),
    "out": attrs.option(attrs.string(), default = None),
    # Writes the fields that change with the load address into the XEX, for
    # `xex_rebase` and for loaders that move modules. The ELF must be linked
    # with --emit-relocs.
    "relocatable": attrs.bool(default = False),
} | _TOOL_ATTRS

_XEX_ATTRS = _MODULE_ATTRS | {
    # An `xex_resources` target: the files that the image embeds by
    # resource name.
    "resources": attrs.option(attrs.dep(providers = [XexResourcesInfo]), default = None),
}

# Cargo project loaded by rust-analyzer in the generated VS Code workspace.
_RUST_PROJECT_ATTRS = {
    "rust_project": attrs.option(attrs.source(), default = None),
}

# The standard library source, for the debugger command files of Rust
# titles.
_SYSROOT_LIBRARY_ATTRS = {
    "_sysroot_library": attrs.dep(default = "xbox360//sysroot:library"),
}

# The rule configures itself, and so the executable, for the console. The
# core variant provides core, alloc and compiler_builtins; the std variant
# also std, and the std_system variant the std of system modules, whose
# threads start in the system process and whose sockets open as the system.
_ELF_ATTRS = _XEX_ATTRS | _RUST_PROJECT_ATTRS | _SYSROOT_LIBRARY_ATTRS | {"elf": attrs.dep()}

xex_core = rule(impl = _xex_impl, attrs = _ELF_ATTRS, cfg = xbox360_core_transition)

xex_std = rule(impl = _xex_impl, attrs = _ELF_ATTRS, cfg = xbox360_std_transition)

xex_std_system = rule(impl = _xex_impl, attrs = _ELF_ATTRS, cfg = xbox360_std_system_transition)

# No C++ runtime exists for the console, so C++ sources compile without
# exceptions, RTTI and the guards of function-local statics.
_CXX_EXTENSIONS = (".cc", ".cpp", ".cxx")
_CXX_FLAGS = ["-fno-exceptions", "-fno-rtti", "-fno-threadsafe-statics"]

# The headers and objects of an `xbox360_c_library` and its dependencies.
Xbox360CLibraryInfo = provider(fields = {
    # Directories that sources include headers from.
    "includes": provider_field(list[Artifact]),
    "objects": provider_field(list[Artifact]),
})

def _c_dependencies(ctx: AnalysisContext) -> (list[Artifact], list[Artifact]):
    """The include directories and objects of `deps` and then `libc`, each once."""
    includes = []
    objects = []
    for dep in ctx.attrs.deps + getattr(ctx.attrs, "crt", []) + ctx.attrs.libc:
        library = dep[Xbox360CLibraryInfo]
        includes.extend([include for include in library.includes if include not in includes])
        objects.extend([obj for obj in library.objects if obj not in objects])
    return includes, objects

def _normalize_rel_path(path: str, attr_name: str) -> str:
    """Normalizes a package-relative path, rejecting absolute paths and '..' segments."""
    if path.startswith("/"):
        fail("{} '{}' must be package-relative".format(attr_name, path))
    parts = []
    for part in path.split("/"):
        if part in ("", "."):
            continue
        if part == "..":
            fail("{} '{}' must not contain '..'".format(attr_name, path))
        parts.append(part)
    return "/".join(parts)

def _compile(
        ctx: AnalysisContext,
        index: int,
        src: Artifact,
        includes: list[Artifact],
        private_headers: list[Artifact] = []) -> Artifact:
    """Compiles a C, C++ or assembly source of a title or library."""
    ext = src.extension.lower()
    is_cxx = ext in _CXX_EXTENSIONS
    is_asm = ext == ".s"
    key = "{}-{}".format(index, src.short_path)
    obj = ctx.actions.declare_output("objects", key + ".o")
    headers_tag = ctx.actions.artifact_tag()
    raw_dep_file = ctx.actions.declare_output("objects", key + ".raw.d")
    raw_dep_out = raw_dep_file.as_output()
    dep_file = ctx.actions.declare_output("objects", key + ".d")
    ctx.actions.run(
        cmd_args(
            ctx.attrs._dep_file_processor[RunInfo],
            "makefile",
            raw_dep_out,
            headers_tag.tag_artifacts(dep_file.as_output()),
            ctx.attrs._clang[RunInfo],
            "--target=" + ctx.attrs._clang[Xbox360ClangInfo].target_triple,
            # clang assumes nothing of library functions, but still calls
            # memcpy, memset and memmove for copies and initializers: the
            # C library of src/sdk/libc defines them. C++ compiles as
            # hosted, where `main` is not mangled, so the C runtime can call it.
            [] if is_cxx else "-ffreestanding",
            "-fno-builtin",
            # Optimization and debug information of the build mode. Debug
            # information stays in the ELF that a debugger loads.
            ctx.attrs._mode_flags,
            [headers_tag.tag_artifacts(cmd_args(include, format = "-I{}")) for include in includes],
            _CXX_FLAGS if is_cxx else [],
            ctx.attrs.compiler_flags,
            ctx.attrs.cxx_compiler_flags if is_cxx else [],
            "-MMD",
            "-MF",
            raw_dep_out,
            "-c",
            # Treat .s and .S identically so lowercase assembly still preprocesses on case-insensitive hosts.
            ["-x", "assembler-with-cpp"] if is_asm else [],
            src,
            "-o",
            obj.as_output(),
            # Included from the directory of `src`.
            headers_tag.tag_artifacts(cmd_args(hidden = private_headers)),
        ),
        category = "cc",
        identifier = key,
        dep_files = {"headers": headers_tag},
    )
    return obj

def _xbox360_c_library_impl(ctx: AnalysisContext) -> list[Provider]:
    includes, dependency_objects = _c_dependencies(ctx)
    if ctx.attrs.header_root and not ctx.attrs.headers:
        fail("header_root '{}' is set with no headers".format(ctx.attrs.header_root))
    root = _normalize_rel_path(ctx.attrs.header_root, "header_root") if ctx.attrs.header_root else ""
    if ctx.attrs.headers:
        prefix = (root + "/") if root else ""
        headers = {}
        for header in ctx.attrs.headers:
            path = header.short_path
            if prefix and not path.startswith(prefix):
                fail("header {} is not under {}".format(path, root))
            rel = path.removeprefix(prefix) if prefix else path
            if rel in headers:
                fail("duplicate header path {}".format(rel))
            headers[rel] = header
        includes = [ctx.actions.symlinked_dir("include", headers)] + includes
    objects = [_compile(ctx, index, src, includes, ctx.attrs.private_headers) for index, src in enumerate(ctx.attrs.srcs)]
    return [
        DefaultInfo(default_outputs = includes + objects),
        Xbox360CLibraryInfo(includes = includes, objects = objects + dependency_objects),
    ]

_C_ATTRS = {
    # After the flags of the build mode, so they can override them.
    "compiler_flags": attrs.list(attrs.string(), default = []),
    "cxx_compiler_flags": attrs.list(attrs.string(), default = []),
    # The C library (src/sdk/libc): its headers come after those of `deps`
    # and its objects link with them. Its functions are weak, so a module's
    # own definitions replace them. [] leaves it out.
    "libc": attrs.list(attrs.dep(providers = [Xbox360CLibraryInfo]), default = ["xbox360//src/sdk:libc"]),
    "private_headers": attrs.list(attrs.source(), default = []),
    "srcs": attrs.list(attrs.source(), default = []),
    "_dep_file_processor": attrs.exec_dep(
        providers = [RunInfo],
        default = "prelude//cxx/tools:dep_file_processor",
    ),
    "_mode_flags": attrs.list(attrs.string(), default = xbox360_c_flags()),
    "_clang": attrs.toolchain_dep(
        providers = [RunInfo, Xbox360ClangInfo],
        default = "toolchains//:clang",
    ),
}

# Headers and C, C++ or assembly sources for C and C++ titles. `headers`
# are included relative to `header_root`, a directory of the package.
# `private_headers` are only for `srcs`, which include them from their own
# directory. `deps` are other libraries, whose headers `srcs` include, and
# `libc` the C library. The objects of `srcs` and `deps` link into each
# title that depends on the library; with --gc-sections, only the sections
# the title reaches stay.
xbox360_c_library = rule(
    impl = _xbox360_c_library_impl,
    attrs = _C_ATTRS | {
        "deps": attrs.list(attrs.dep(providers = [Xbox360CLibraryInfo]), default = []),
        "header_root": attrs.string(default = ""),
        "headers": attrs.list(attrs.source(), default = []),
    },
)

def _c_module_impl(ctx: AnalysisContext) -> list[Provider]:
    includes, library_objects = _c_dependencies(ctx)
    objects = [_compile(ctx, index, src, includes, ctx.attrs.private_headers) for index, src in enumerate(ctx.attrs.srcs)] + library_objects
    link_script = ctx.attrs.link_script or _generated_link_script(ctx, ctx.attrs.manifest)

    image = ctx.actions.declare_output("image")
    ctx.actions.run(
        cmd_args(
            ctx.attrs._clang[Xbox360ClangInfo].linker,
            "-flavor",
            "gnu",
            objects,
            "--gc-sections",
            # No dynamic loader protects a RELRO segment; without it
            # .init_array shares the data segment.
            "-z",
            "norelro",
            ["--emit-relocs"] if ctx.attrs.relocatable else [],
            cmd_args(link_script, format = "-T{}"),
            "--no-rosegment",
            "-o",
            image.as_output(),
        ),
        category = "link",
    )

    reservations = _check_reservations(ctx, image)
    xex = _xex_link(ctx, image, [reservations])
    return [
        DefaultInfo(default_output = xex, sub_targets = {
            "elf": [DefaultInfo(default_output = image)],
            "reservations": [DefaultInfo(default_output = reservations)],
        } | _debugger_files(ctx, xex, image, None, None)),
    ] + _run_info(ctx, xex)

# A XEX from C and C++ sources. The configured clang compiles them for
# big-endian PowerPC with the C library of src/sdk/libc (`libc`) and no C++
# library, and its linker links the objects with --gc-sections and the GNU
# ld script `link_script`, by default the one xex-link derives from
# `manifest`. The rule configures itself for the console.
_c_module = rule(
    impl = _c_module_impl,
    cfg = xbox360_core_transition,
    attrs = _XEX_ATTRS | _C_ATTRS | {
        "crt": attrs.list(attrs.dep(providers = [Xbox360CLibraryInfo]), default = []),
        "deps": attrs.list(attrs.dep(providers = [Xbox360CLibraryInfo]), default = []),
        "link_script": attrs.option(attrs.source(), default = None),
    },
)

def _xdk_module_impl(ctx: AnalysisContext) -> list[Provider]:
    pe, imagexex = xdk_module(
        ctx,
        srcs = ctx.attrs.srcs,
        headers = ctx.attrs.private_headers,
        compiler_flags = ctx.attrs._mode_flags + ctx.attrs.compiler_flags,
        linker_flags = ctx.attrs.linker_flags,
        libraries = ctx.attrs.xdk_libraries,
        dll = ctx.attrs.kind != "title",
    )
    xex = _xex_link(ctx, imagexex, [], xdk_pe = pe)
    return [
        DefaultInfo(default_output = xex, sub_targets = {
            "pe": [DefaultInfo(default_output = pe)],
        }),
    ] + _run_info(ctx, xex)

# A XEX from C and C++ sources by the compiler and linker of the installed
# Xbox 360 SDK. xex-link gives it the kind and the metadata of `manifest`.
# `[pe]` is the file that the SDK linker wrote.
_xdk_module = rule(
    impl = _xdk_module_impl,
    attrs = _MODULE_ATTRS | XDK_ATTRS | {
        "compiler_flags": attrs.list(attrs.string(), default = []),
        # Options of link.exe.
        "linker_flags": attrs.list(attrs.string(), default = []),
        "private_headers": attrs.list(attrs.source(), default = []),
        "srcs": attrs.list(attrs.source()),
        # Import and static libraries of lib/xbox: the release ones, not
        # their variants with debug checks or instrumentation (d3d9d.lib,
        # d3d9i.lib, d3d9ltcg.lib).
        "xdk_libraries": attrs.list(attrs.string(), default = ["xapilib.lib", "xboxkrnl.lib"]),
        "_mode_flags": attrs.list(attrs.string(), default = xdk_c_flags()),
    },
)

def _rlib(dep: Dependency) -> Artifact:
    # Executables for the console link statically (no position-independent
    # code), as with the target specification's relocation model. The
    # `link` rlibs hold the code; `full` ones only metadata.
    return dep[RustLinkInfo].strategies[LinkStrategy("static")].outputs[MetadataKind("link")]

def _dependency_dirs(dep: Dependency) -> cmd_args:
    """`-Ldependency` for the directory of each of `dep`'s transitive rlibs."""
    transitive = dep[RustLinkInfo].strategies[LinkStrategy("static")].transitive_deps[MetadataKind("link")]
    return cmd_args(transitive.project_as_args("artifacts_args"), format = "-Ldependency={}", parent = 1)

def _proc_macro_dirs(ctx: AnalysisContext, deps: list[Dependency]) -> cmd_args:
    """`-Ldependency` for the directory of each proc macro that the transitive
    rlibs use: rustc loads a crate's proc macros to read its metadata."""
    available = get_available_proc_macros(ctx)
    labels = {}
    for dep in deps:
        markers = dep[RustLinkInfo].strategies[LinkStrategy("static")].transitive_proc_macro_deps
        for marker in markers:
            labels[marker] = None
    dylibs = [available[label][RustProcMacroInfo].dylib for label in sorted(labels)]
    return cmd_args(dylibs, format = "-Ldependency={}", parent = 1)

def _extern(dep: Dependency, options: str = "") -> cmd_args:
    crate = dep[RustLinkInfo].crate.simple
    return cmd_args(_rlib(dep), format = "--extern=" + options + crate + "={}")

def _check_rustc_flags(flags: list[str]):
    """Fails on flags that change rustc's link: `xex_from_assembly` repeats
    that link with fixed arguments and would no longer reproduce it."""
    for index, flag in enumerate(flags):
        option = flags[index + 1] if flag == "-C" and index + 1 < len(flags) else flag.removeprefix("-C")
        if option.startswith("link") or flag.startswith("-l"):
            fail("rustc_flags may not change the link: `{}`".format(option if option.startswith("link") else flag))

def _xbox360_executable_impl(ctx: AnalysisContext) -> list[Provider]:
    toolchain = ctx.attrs._rust_toolchain[RustToolchainInfo]
    _check_rustc_flags(ctx.attrs.rustc_flags)
    link_script = ctx.attrs.link_script or _generated_link_script(ctx, ctx.attrs.manifest)
    sysroot = toolchain.explicit_sysroot_deps
    compiler_builtins = [dep for dep in sysroot.others if dep[RustLinkInfo].crate.simple == "compiler_builtins"]
    len(compiler_builtins) == 1 or fail("the toolchain provides no compiler_builtins")

    # The options the prelude passes for the standard library crates.
    # `force` links std even into a crate that does not name it.
    sysroot_externs = [_extern(sysroot.core, "noprelude,nounused:")]
    if sysroot.std:
        sysroot_externs.append(_extern(sysroot.std, "noprelude,nounused,force:"))
    if sysroot.panic_abort:
        sysroot_externs.append(_extern(sysroot.panic_abort, "noprelude,nounused:"))
    sysroot_externs.extend([_extern(dep, "noprelude,nounused:") for dep in sysroot.others])
    sysroot_crates = [dep for dep in [sysroot.core, sysroot.std, sysroot.panic_abort] if dep] + sysroot.others

    srcs = ctx.actions.symlinked_dir("srcs", {src.short_path: src for src in ctx.attrs.srcs})
    empty_sysroot = ctx.actions.symlinked_dir("sysroot", {})
    assembly = ctx.actions.declare_output("{}.s".format(ctx.attrs.crate))
    obj = ctx.actions.declare_output("{}.o".format(ctx.attrs.crate))
    image = ctx.actions.declare_output(ctx.attrs.crate)

    ctx.actions.run(
        cmd_args(
            toolchain.compiler,
            cmd_args(srcs, format = "{}/" + ctx.attrs.crate_root),
            "--crate-name=" + ctx.attrs.crate,
            "--crate-type=bin",
            "--edition=" + ctx.attrs.edition,
            "--target=" + toolchain.rustc_target_triple,
            # Only the crates passed with --extern.
            cmd_args(empty_sysroot, format = "--sysroot={}"),
            ['--cfg=feature="{}"'.format(feature) for feature in ctx.attrs.features],
            [_extern(dep) for dep in ctx.attrs.deps],
            sysroot_externs,
            [_dependency_dirs(dep) for dep in ctx.attrs.deps + sysroot_crates],
            _proc_macro_dirs(ctx, ctx.attrs.deps),
            cmd_args(srcs, format = "--remap-path-prefix={}/=" + ctx.label.package + "/"),
            # Debug information names files relative to the project root,
            # as with the prelude's Rust rules.
            "-Zremap-cwd-prefix=.",
            cmd_args(ctx.attrs._rust_lld[RunInfo], format = "-Clinker={}"),
            cmd_args(link_script, format = "-Clink-arg=-T{}"),
            "-Clink-arg=--no-rosegment",
            "-Cstrip=symbols",
            toolchain.rustc_flags,
            toolchain.rustc_binary_flags,
            ctx.attrs.rustc_flags,
            # The assembly is the whole program only as one fat LTO unit.
            "-Clto=fat",
            "-Ccodegen-units=1",
            cmd_args("--emit=asm=", assembly.as_output(), ",obj=", obj.as_output(), ",link", delimiter = ""),
            "-o",
            image.as_output(),
        ),
        env = ctx.attrs.env | {
            "CARGO_MANIFEST_DIR": srcs,
            # The toolchain's console flags include unstable options.
            "RUSTC_BOOTSTRAP": "1",
            "RUST_TARGET_PATH": toolchain.rust_target_path[DefaultInfo].default_outputs[0],
        },
        category = "rustc",
    )

    return [
        DefaultInfo(default_output = image, sub_targets = {
            "asm": [DefaultInfo(default_output = assembly)],
            "obj": [DefaultInfo(default_output = obj)],
        }),
        Xbox360ExecutableInfo(
            assembly = assembly,
            compiler_builtins = _rlib(compiler_builtins[0]),
            image = image,
            link_script = link_script,
            object = obj,
        ),
    ]

_EXECUTABLE_ATTRS = {
    "crate": attrs.string(),
    "crate_root": attrs.string(),
    # Proc macros reach the rule as plugins, built for the execution platform.
    "deps": attrs.list(attrs.dep(providers = [RustLinkInfo], pulls_plugins = [RustProcMacroPlugin]), default = []),
    # The default edition of the toolchain (toolchains.bzl).
    "edition": attrs.string(default = "2021"),
    "env": attrs.dict(attrs.string(), attrs.string(), default = {}),
    "features": attrs.list(attrs.string(), default = []),
    "kind": _KIND,
    "labels": attrs.list(attrs.string(), default = []),
    # The manifest from which xex-link generates the GNU ld script.
    "manifest": attrs.option(attrs.source(), default = None),
    # An explicit script overrides the one generated from `manifest`.
    "link_script": attrs.option(attrs.source(), default = None),
    # Flags that change the link are rejected; see `_check_rustc_flags`.
    "rustc_flags": attrs.list(attrs.string(), default = []),
    "srcs": attrs.list(attrs.source(), default = []),
    "_rust_lld": attrs.exec_dep(providers = [RunInfo], default = "toolchains//:rust-lld"),
    "_rust_toolchain": toolchains_common.rust(),
    "_xex_link": attrs.exec_dep(providers = [RunInfo], default = "xbox360//src/crates/xex-link:xex-link"),
}

# A binary crate for the console. The rules configure themselves for the
# console, so host builds include them. The core variant provides core,
# alloc and compiler_builtins; the std variant also std, and the std_system
# variant the std of system modules.
xbox360_executable_core = rule(
    impl = _xbox360_executable_impl,
    attrs = _EXECUTABLE_ATTRS,
    cfg = xbox360_core_transition,
    uses_plugins = [RustProcMacroPlugin],
)

xbox360_executable_std = rule(
    impl = _xbox360_executable_impl,
    attrs = _EXECUTABLE_ATTRS,
    cfg = xbox360_std_transition,
    uses_plugins = [RustProcMacroPlugin],
)

xbox360_executable_std_system = rule(
    impl = _xbox360_executable_impl,
    attrs = _EXECUTABLE_ATTRS,
    cfg = xbox360_std_system_transition,
    uses_plugins = [RustProcMacroPlugin],
)

# Assembles `module.s` with rustc: module-level assembly passes through
# LLVM's assembly parser, as with llvm-mc, for the target specification's
# CPU and features. The crate has no other items, so the object holds only
# the assembly.
_ASSEMBLER_CRATE = """\
#![feature(no_core, rustc_attrs, decl_macro)]
#![allow(internal_features)]
#![no_core]

#[rustc_builtin_macro]
macro global_asm($($arguments:tt)*) {}

#[rustc_builtin_macro]
macro include_str($($arguments:tt)*) {}

global_asm!(include_str!("module.s"), options(raw));
"""

def _assemble(ctx: AnalysisContext, assembly: Artifact) -> Artifact:
    toolchain = ctx.attrs._rust_toolchain[RustToolchainInfo]
    crate = ctx.actions.symlinked_dir("assembler", {
        "module.rs": ctx.actions.write("assembler.rs", _ASSEMBLER_CRATE),
        "module.s": assembly,
    })
    obj = ctx.actions.declare_output("module.o")
    ctx.actions.run(
        cmd_args(
            toolchain.compiler,
            cmd_args(crate, format = "{}/module.rs"),
            "--crate-name=module",
            "--crate-type=lib",
            "--edition=2024",
            "--target=" + toolchain.rustc_target_triple,
            # Custom target specifications are unstable.
            "-Zunstable-options",
            # The CPU and features of the console flags, which the LTO unit
            # was compiled for.
            toolchain.rustc_flags,
            # The crate has no code of its own; the assembly carries the
            # debug information of the LTO unit.
            "-Cdebuginfo=none",
            "--emit=obj",
            # rustc writes its intermediate files next to the output, which
            # is private to this action, rather than in the working directory.
            "-o",
            obj.as_output(),
        ),
        env = {
            "RUSTC_BOOTSTRAP": "1",
            "RUST_TARGET_PATH": toolchain.rust_target_path[DefaultInfo].default_outputs[0],
        },
        category = "assemble",
    )
    return obj

def _link(
        ctx: AnalysisContext,
        executable: Xbox360ExecutableInfo,
        obj: Artifact,
        name: str,
        strip: bool,
        emit_relocs: bool = False) -> Artifact:
    image = ctx.actions.declare_output(name)

    # The command rustc runs to link the executable, with `obj` as its code
    # generation unit. `_check_link` confirms that it is.
    ctx.actions.run(
        cmd_args(
            ctx.attrs._rust_lld[RunInfo],
            "-flavor",
            "gnu",
            obj,
            "--as-needed",
            "-Bstatic",
            executable.compiler_builtins,
            "-Bdynamic",
            "-z",
            "noexecstack",
            "-o",
            image.as_output(),
            "--gc-sections",
            ["--strip-all"] if strip else [],
            ["--emit-relocs"] if emit_relocs else [],
            cmd_args(executable.link_script, format = "-T{}"),
            "--no-rosegment",
        ),
        category = "link",
        identifier = name,
    )
    return image

def _check_link(ctx: AnalysisContext, executable: Xbox360ExecutableInfo) -> Artifact:
    """Links the object rustc linked as `_link` does, and compares the images."""
    image = _link(ctx, executable, executable.object, "rustc-image", strip = True)
    result = ctx.actions.declare_output("link-check")
    ctx.actions.run(
        cmd_args(
            ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
            ctx.attrs._compare_files,
            result.as_output(),
            executable.image,
            image,
        ),
        category = "link_check",
    )
    return result

def _xex_from_assembly_impl(ctx: AnalysisContext) -> list[Provider]:
    executable = ctx.attrs.executable[Xbox360ExecutableInfo]
    rewrite = ctx.attrs._asm_rewrite[RunInfo]
    assembly = executable.assembly
    sub_targets = {}
    checks = []

    if ctx.attrs.rewrite:
        rewritten = ctx.actions.declare_output("rewritten.s")
        scope = ctx.actions.declare_output("scope")
        refusals = ctx.actions.declare_output("refusals")
        report = ctx.actions.declare_output("rewrite-report")
        _write_stdout(
            ctx,
            report,
            cmd_args(
                rewrite,
                "rewrite",
                assembly,
                rewritten.as_output(),
                "--scope",
                scope.as_output(),
                "--refusals",
                refusals.as_output(),
            ),
            category = "asm_rewrite",
        )
        assembly = rewritten
        sub_targets["refusals"] = [DefaultInfo(default_output = refusals)]
        sub_targets["rewrite-report"] = [DefaultInfo(default_output = report)]

    obj = _assemble(ctx, assembly)

    # xex-link copies only the loaded sections, so the image with symbols
    # and debug information is also the debugger's ELF.
    image = _link(ctx, executable, obj, "image", strip = False, emit_relocs = ctx.attrs.relocatable)

    if ctx.attrs.rewrite:
        disassembly = ctx.actions.declare_output("disassembly")
        _write_stdout(
            ctx,
            disassembly,
            cmd_args(ctx.attrs._llvm_objdump[RunInfo], "-d", "--no-show-raw-insn", image),
            category = "disassemble",
        )
        audit = ctx.actions.declare_output("audit")
        _write_stdout(
            ctx,
            audit,
            cmd_args(rewrite, "audit", disassembly, "--scope", scope),
            category = "asm_audit",
        )
        checks.append(audit)
        sub_targets["audit"] = [DefaultInfo(default_output = audit)]
        sub_targets["disassembly"] = [DefaultInfo(default_output = disassembly)]

    reservations = _check_reservations(ctx, image)
    checks.append(reservations)
    checks.append(_check_link(ctx, executable))

    xex = _xex_link(ctx, image, checks)

    sub_targets["asm"] = [DefaultInfo(default_output = assembly)]
    sub_targets["elf"] = [DefaultInfo(default_output = image)]
    sub_targets["reservations"] = [DefaultInfo(default_output = reservations)]
    sub_targets |= _debugger_files(ctx, xex, image, ctx.attrs._sysroot_library, ctx.attrs.rust_project)
    return [DefaultInfo(default_output = xex, sub_targets = sub_targets)] + _run_info(ctx, xex)

# A XEX assembled and linked from the assembly of an `xbox360_executable_*`
# target. The rule configures itself for the console; the executable keeps
# its own configuration.
xex_from_assembly = rule(
    impl = _xex_from_assembly_impl,
    cfg = xbox360_core_transition,
    attrs = _XEX_ATTRS | _RUST_PROJECT_ATTRS | _SYSROOT_LIBRARY_ATTRS | {
        "executable": attrs.dep(providers = [Xbox360ExecutableInfo]),
        "rewrite": attrs.bool(default = True),
        "_compare_files": attrs.source(default = "xbox360//buck:compare_files.py"),
        "_llvm_objdump": attrs.exec_dep(providers = [RunInfo], default = "toolchains//:llvm-objdump"),
        "_rust_lld": attrs.exec_dep(providers = [RunInfo], default = "toolchains//:rust-lld"),
        "_rust_toolchain": toolchains_common.rust(),
    },
)

# The rules of each standard library choice of a Rust module.
_EXECUTABLE_RULES = {
    "core": xbox360_executable_core,
    "std": xbox360_executable_std,
    "std-system": xbox360_executable_std_system,
}

_XEX_RULES = {
    "core": xex_core,
    "std": xex_std,
    "std-system": xex_std_system,
}

def _rust_module(
        name: str,
        kind: str,
        manifest: str | None,
        relocatable: bool,
        resources: str | None,
        link_script: str | None = None,
        out: str | None = None,
        rust_project: str | None = None,
        std: bool = False,
        rewrite: bool = False,
        rustc_flags: list[str] = [],
        visibility: list[str] = [],
        **kwargs):
    """`_module` for a crate.

    `rust_project` names the Cargo manifest used by the `[vscode]` subtarget
    for Rust Analyzer. `std = True` selects the standard library, that of
    system modules for a system module: its threads start in the system
    process, which keeps them when the title exits, and its sockets open as
    the system rather than as the title. Otherwise the crate is `no_std` and
    may use core and alloc. Other arguments are those of `rust_binary`.

    With `rewrite`, the executable is an `xbox360_executable_*` target,
    which takes the `srcs`, `crate_root`, `edition`, `deps`, `features` and
    `env` of `rust_binary`, and `xex_from_assembly` replaces its
    callee-saved register saves and restores with shared helper routines.
    """
    sysroot = "core" if not std else "std-system" if kind == "system-module" else "std"
    crate = kwargs.pop("crate", name.replace("-", "_"))

    # Applies to every rule of the module, so that a module limited to one
    # code generation (such as VMX128 code on PPC64) is skipped elsewhere.
    compatible_with = kwargs.pop("target_compatible_with", [])
    if link_script:
        native.export_file(
            name = name + "-link-script",
            src = link_script,
            target_compatible_with = compatible_with,
        )
    else:
        xex_link_script(
            name = name + "-link-script",
            kind = kind,
            manifest = manifest,
            target_compatible_with = compatible_with,
        )
    if rewrite:
        _EXECUTABLE_RULES[sysroot](
            name = name + "-executable",
            crate = crate,
            link_script = ":{}-link-script".format(name),
            rustc_flags = rustc_flags,
            target_compatible_with = compatible_with,
            **kwargs
        )
        xex_from_assembly(
            name = name,
            executable = ":{}-executable".format(name),
            kind = kind,
            manifest = manifest,
            out = out,
            relocatable = relocatable,
            resources = resources,
            rust_project = rust_project,
            target_compatible_with = compatible_with,
            visibility = visibility,
        )
        return

    native.rust_binary(
        name = name + "-elf",
        crate = crate,
        # A static link strategy keeps the target's static relocation model;
        # the prelude otherwise compiles position-independent code.
        link_style = "static",
        rustc_flags = [
            "-Clink-arg=-T$(location :{}-link-script)".format(name),
            "-Clink-arg=--no-rosegment",
        ] + (["-Clink-arg=--emit-relocs"] if relocatable else []) + rustc_flags,
        target_compatible_with = ["xbox360//platforms:target[xbox]"] + compatible_with,
        **kwargs
    )
    _XEX_RULES[sysroot](
        name = name,
        elf = ":{}-elf".format(name),
        kind = kind,
        manifest = manifest,
        out = out,
        relocatable = relocatable,
        rust_project = rust_project,
        resources = resources,
        target_compatible_with = compatible_with,
        visibility = visibility,
    )

# What compiles a module, and the attributes that only some of them take.
_LLVM = "C and C++ with LLVM"
_RUST = "a Rust crate"
_XDK = "compiler = \"xdk\""
_COMPILER_ATTRIBUTES = {
    "compiler_flags": [_LLVM, _XDK],
    "crt": [_LLVM],
    "cxx_compiler_flags": [_LLVM],
    "deps": [_LLVM, _RUST],
    "edition": [_RUST],
    "features": [_RUST],
    "libc": [_LLVM],
    "link_script": [_LLVM, _RUST],
    "linker_flags": [_XDK],
    "private_headers": [_LLVM, _XDK],
    "resources": [_LLVM, _RUST],
    "rewrite": [_RUST],
    "rust_project": [_RUST],
    "rustc_flags": [_RUST],
    "std": [_RUST],
    "xdk_libraries": [_XDK],
}

def _module(
        name: str,
        kind: str,
        srcs: list[str],
        compiler: str = "llvm",
        crate_root: str | None = None,
        manifest: str | None = None,
        relocatable: bool = False,
        **kwargs):
    """Builds `name.xex`, a module of `kind`.

    `manifest` is the xex-link manifest with the module's XEX metadata; every
    key has a default for the kind of the module. `resources` maps resource
    names (1 to 8 bytes) to the files, or targets, that the image embeds under
    them, or names an `xex_resources` target. `link_script` is the GNU ld
    script that places the sections; by default xex-link derives it from the
    manifest. `relocatable` lists the fields that change with the load address
    in the XEX, so that `xex_rebase` can move it without another link.
    `target_compatible_with` sees the console, not the host. To build a module
    only on some hosts, choose its value with `host_info()`, for example
    `[] if host_info().os.is_windows else ["prelude//:none"]`.

    With `crate_root` the module is a Rust crate (`_rust_module`). Otherwise
    `srcs` are C, C++ and assembly. `compiler_flags` apply to every source,
    `cxx_compiler_flags` only to C++ sources (.cc, .cpp, .cxx), after the
    flags of the build mode. `deps` are `xbox360_c_library` targets. `crt` is
    the C runtime, which brings the Xbox 360 headers and import thunks: by
    default `xbox360//src/sdk:crt`, which calls `main`, for a title and
    `xbox360//src/sdk:crt-dll`, which calls `DllMain`, for the others. With
    `crt = []` the sources define `_start`.

    `compiler = "xdk"` compiles C and C++ with the installed Xbox 360 SDK
    (xdk.bzl) and its own headers and C runtime. It takes `srcs`,
    `private_headers`, `compiler_flags`, `linker_flags` and `xdk_libraries`,
    the libraries of the SDK to link. Its exports are those of the SDK linker,
    so its manifest has no `[exports]`.
    """
    if relocatable and kind == "title":
        fail("{}: a title cannot be relocatable, because it starts before anything else can take its address".format(name))
    if compiler not in ("llvm", "xdk"):
        fail("{}: compiler must be \"llvm\" or \"xdk\", not {}".format(name, repr(compiler)))
    if compiler == "xdk" and crate_root:
        fail("{}: compiler = \"xdk\" compiles C and C++; remove it or crate_root".format(name))

    language = _RUST if crate_root else _XDK if compiler == "xdk" else _LLVM
    for attribute in kwargs:
        languages = _COMPILER_ATTRIBUTES.get(attribute, [language])
        if language not in languages:
            fail("{}: {} is an attribute for {}, not for {}".format(name, attribute, " or ".join(languages), language))

    resources = kwargs.pop("resources", None)
    if type(resources) == type({}):
        xex_resources(
            name = name + "-resources",
            files = resources,
            target_compatible_with = kwargs.get("target_compatible_with", []),
        )
        resources = ":{}-resources".format(name)

    if crate_root:
        _rust_module(
            name = name,
            crate_root = crate_root,
            kind = kind,
            manifest = manifest,
            relocatable = relocatable,
            resources = resources,
            srcs = srcs,
            **kwargs
        )
    elif compiler == "xdk":
        _xdk_module(
            name = name,
            kind = kind,
            manifest = manifest,
            relocatable = relocatable,
            srcs = srcs,
            target_compatible_with = XDK_COMPATIBLE_WITH + kwargs.pop("target_compatible_with", []),
            **kwargs
        )
    else:
        crt = "xbox360//src/sdk:crt" if kind == "title" else "xbox360//src/sdk:crt-dll"
        _c_module(
            name = name,
            crt = kwargs.pop("crt", [crt]),
            kind = kind,
            manifest = manifest,
            relocatable = relocatable,
            resources = resources,
            srcs = srcs,
            **kwargs
        )

def xbox360_title(name: str, srcs: list[str], **kwargs):
    """A game or application. The attributes are those of `_module`."""
    _module(name = name, kind = "title", srcs = srcs, **kwargs)

def xbox360_title_dll(name: str, srcs: list[str], **kwargs):
    """A DLL that a title loads into its process with `XexLoadImage`. The
    attributes are those of `_module`."""
    _module(name = name, kind = "title-dll", srcs = srcs, **kwargs)

def xbox360_system_module(name: str, srcs: list[str], **kwargs):
    """A module in the system process, which stays loaded when a title ends.
    The attributes are those of `_module`."""
    _module(name = name, kind = "system-module", srcs = srcs, **kwargs)

def _xex_rebase_impl(ctx: AnalysisContext) -> list[Provider]:
    xex = ctx.actions.declare_output(ctx.attrs.out or ctx.label.name + ".xex")
    ctx.actions.run(
        cmd_args(
            ctx.attrs._xex_relocations[RunInfo],
            "rebase",
            ctx.attrs.xex[DefaultInfo].default_outputs[0],
            "--load-address",
            "0x%x" % ctx.attrs.load_address,
            "--output",
            xex.as_output(),
        ),
        category = "xex_rebase",
        # `xex` may hold libraries of the Microsoft SDK.
        **XDK_ACTION
    )
    return [DefaultInfo(default_output = xex)]

# The XEX `xex`, built with `relocatable`, moved to `load_address` and signed
# again with the development key: the file that a link at that address gives.
xex_rebase = rule(
    impl = _xex_rebase_impl,
    attrs = {
        "load_address": attrs.int(),
        "out": attrs.option(attrs.string(), default = None),
        "xex": attrs.dep(),
        "_xex_relocations": attrs.exec_dep(
            providers = [RunInfo],
            default = "xbox360//src/crates/xex-relocations:xex-relocations",
        ),
    },
)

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
        "_compare_files": attrs.source(default = "xbox360//buck:compare_files.py"),
        "_python_bootstrap_toolchain": _TOOL_ATTRS["_python_bootstrap_toolchain"],
    },
)

# Local resource type of the development kit in `[xbox360] console_xbdm`.
_DEVKIT_RESOURCE = "xbox360_devkit"

# The label of the tests that use the kit, by which a selection of tests can
# leave them out.
_DEVKIT_LABEL = "devkit"

# The settings of the tests on the kit, in `[xbox360]`. They run only with
# `run_devkit_tests = true`, and each holds the host lock `devkit_lock` for
# its whole run (run_title.py).
_DEVKIT_ATTRS = {
    "_devkit_lock": attrs.string(default = read_root_config("xbox360", "devkit_lock") or ""),
    "_devkit_lock_timeout": attrs.int(default = int(read_root_config("xbox360", "devkit_lock_timeout") or "3600")),
    "_run_devkit_tests": attrs.bool(
        default = (read_root_config("xbox360", "run_devkit_tests") or "false").lower() in ["1", "true", "yes", "on"],
    ),
}

def _xbox360_devkit_impl(ctx: AnalysisContext) -> list[Provider]:
    setup = cmd_args(
        ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter,
        ctx.attrs._run_title,
        "--probe",
        "--lock-timeout",
        str(ctx.attrs._devkit_lock_timeout),
    )
    if ctx.attrs._run_devkit_tests:
        setup.add("--run-tests")
    if ctx.attrs._devkit_lock:
        setup.add("--lock", ctx.attrs._devkit_lock)
    xbdm_tool_fallback = ctx.attrs._xbdm_tool_fallback.get(RunInfo)
    if xbdm_tool_fallback:
        setup.add("--fallback-xbdm-tool", xbdm_tool_fallback)
    if ctx.attrs._xbdm_tool:
        setup.add("--xbdm-tool", ctx.attrs._xbdm_tool)
    if ctx.attrs._console_xbdm:
        setup.add("--host", ctx.attrs._console_xbdm)
    return [
        DefaultInfo(),
        LocalResourceInfo(
            setup = setup,
            resource_env_vars = {
                "XBOX360_DEVKIT": "host",
                "XBOX360_DEVKIT_LOCK": "lock",
                "XBOX360_DEVKIT_LOCK_TIMEOUT": "lock_timeout",
            },
        ),
    ]

# The kit as a pool of one resource, so that its tests run one at a time.
# The resource's host is empty when `run_devkit_tests` is off, when no
# console is configured or when the configured one does not answer, and the
# tests then report a skip. Without `run_devkit_tests` the console is not
# contacted. `XBOX360_DEVKIT_LOCK` names the host lock that a test holds
# while it uses the kit, and `XBOX360_DEVKIT_LOCK_TIMEOUT` the seconds that
# it waits for it.
xbox360_devkit = rule(
    impl = _xbox360_devkit_impl,
    attrs = _DEVKIT_ATTRS | {
        "_console_xbdm": _TOOL_ATTRS["_console_xbdm"],
        "_python_bootstrap_toolchain": _TOOL_ATTRS["_python_bootstrap_toolchain"],
        "_run_title": _TOOL_ATTRS["_run_title"],
        "_xbdm_tool": _TOOL_ATTRS["_xbdm_tool"],
        "_xbdm_tool_fallback": _TOOL_ATTRS["_xbdm_tool_fallback"],
    },
)

def _parse_devkit_listing(listing: str) -> list[dict[str, str]]:
    name = listing.strip()
    return [{"filter": name, "name": name}]

# The last line of a devkit test: `RESULT <status> <name>: <message>`.
_DEVKIT_STATUS = ["PASS", "FAIL", "SKIP"]

def _parse_devkit_result(stdout: str, stderr: str, exit_code: int) -> list[dict[str, typing.Any]]:
    result = None
    for line in stdout.splitlines():
        if line.startswith("RESULT "):
            result = line.removeprefix("RESULT ")
    if result == None:
        return []

    status, _, rest = result.partition(" ")
    name, _, message = rest.partition(": ")
    if status not in _DEVKIT_STATUS:
        return []
    if status != "FAIL" and exit_code != 0:
        status = "FAIL"

    details = None
    if status == "FAIL":
        details = "---- STDOUT ----\n{}\n---- STDERR ----\n{}\n".format(stdout, stderr)
    return [{
        "details": details,
        "message": message or None,
        "name": name,
        "status": status,
    }]

def _xbox360_devkit_test_impl(ctx: AnalysisContext) -> list[Provider]:
    xex = ctx.attrs.title[DefaultInfo].default_outputs[0]
    python = ctx.attrs._python_bootstrap_toolchain[PythonBootstrapToolchainInfo].interpreter
    name = ctx.attrs.title.label.name
    listing_command = [python, "-c", "print({})".format(repr(name))]
    if not ctx.attrs._run_devkit_tests:
        # Neither the title nor the kit: the test only reports its skip.
        return [
            DefaultInfo(default_output = xex),
            InternalRunnerTestInfo(
                type = "xbox360_devkit",
                listing_command = listing_command,
                command = [cmd_args(python, ctx.attrs._run_title, "--test", "--tests-off")],
                labels = ctx.attrs.labels,
                parse_test_listing = _parse_devkit_listing,
                parse_test_result = _parse_devkit_result,
            ),
        ]

    test = cmd_args("--test", "--ready", ctx.attrs.ready, "--timeout", str(ctx.attrs.timeout))
    for prefix in ctx.attrs.failure_prefixes:
        test.add("--failure-prefix", prefix)
    for argument in ctx.attrs.title_arguments:
        test.add("--title-argument", argument)
    if ctx.attrs.reboot:
        test.add("--reboot")
    return [
        DefaultInfo(default_output = xex),
        InternalRunnerTestInfo(
            type = "xbox360_devkit",
            listing_command = listing_command,
            command = [_run_title_command(ctx, xex, test = test)],
            labels = ctx.attrs.labels,
            local_resources = {_DEVKIT_RESOURCE: ctx.attrs._devkit.label},
            required_local_resources = [
                RequiredTestLocalResource(_DEVKIT_RESOURCE, listing = False, execution = True),
            ],
            parse_test_listing = _parse_devkit_listing,
            parse_test_result = _parse_devkit_result,
        ),
    ]

_xbox360_devkit_test = rule(
    impl = _xbox360_devkit_test_impl,
    attrs = _TOOL_ATTRS | _DEVKIT_ATTRS | {
        "failure_prefixes": attrs.list(attrs.string(), default = []),
        "labels": attrs.list(attrs.string(), default = []),
        "ready": attrs.string(),
        "reboot": attrs.bool(default = False),
        "timeout": attrs.int(default = 300),
        "title": attrs.dep(),
        "title_arguments": attrs.list(attrs.string(), default = []),
        "_devkit": attrs.dep(providers = [LocalResourceInfo], default = "xbox360//buck:devkit"),
    },
)

def xbox360_devkit_test(name: str, labels: list[str] = [], **kwargs):
    """Runs `title` on the development kit and follows its debug output.

    The test passes on a line equal to `ready`, and fails on a line that
    starts with one of `failure_prefixes`, on an exception, when the title
    ends first and after `timeout` seconds. With `reboot` the console then
    restarts into its default title, for titles that do not end by
    themselves.

    It runs only with `[xbox360] run_devkit_tests = true`; otherwise it
    reports a skip without building the title or contacting the console. It
    is also skipped without a kit (`xbox360_devkit`). While it uploads, runs
    and restarts the title it holds the host lock `[xbox360] devkit_lock`.
    The target carries the `devkit` label.
    """
    _xbox360_devkit_test(
        name = name,
        labels = labels + ([] if _DEVKIT_LABEL in labels else [_DEVKIT_LABEL]),
        **kwargs
    )
