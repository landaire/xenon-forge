"""Host tests of C sources that also compile for the console."""

def _xbox360_c_host_test_impl(ctx: AnalysisContext) -> list[Provider]:
    entries = {path.short_path: path for path in ctx.attrs.srcs + ctx.attrs.headers}
    include_flags = []
    for directory in ctx.attrs.include_directories:
        normalized = directory.strip("/")
        if normalized in ("", "."):
            include_flags.append("")
        else:
            prefix = normalized + "/"
            if not any([path.startswith(prefix) for path in entries]):
                fail("include_directories entry '{}' matches no declared srcs or headers".format(directory))
            include_flags.append(normalized)
    tree = ctx.actions.symlinked_dir("srcs", entries)
    test = ctx.actions.declare_output(ctx.label.name)
    ctx.actions.run(
        cmd_args(
            ctx.attrs._clang[RunInfo],
            ctx.attrs._host_flags,
            [
                cmd_args(tree, format = "-I{}/" + directory if directory else "-I{}")
                for directory in include_flags
            ],
            ctx.attrs.compiler_flags,
            [cmd_args(tree, format = "{}/" + src.short_path) for src in ctx.attrs.srcs],
            "-o",
            test.as_output(),
        ),
        category = "cc_host_test",
    )
    return [
        DefaultInfo(default_output = test),
        RunInfo(args = cmd_args(test)),
        ExternalRunnerTestInfo(
            type = "custom",
            command = [test],
        ),
    ]

# A test executable for the host from C `srcs`, which include `headers` from
# their own directories and from `include_directories` (relative to the
# package), compiled and linked against the host C library by the clang of
# the PPC64 LLVM with `compiler_flags`. The test passes when it exits with 0.
xbox360_c_host_test = rule(
    impl = _xbox360_c_host_test_impl,
    attrs = {
        "compiler_flags": attrs.list(attrs.string(), default = []),
        "headers": attrs.list(attrs.source(), default = []),
        "include_directories": attrs.list(attrs.string(), default = []),
        "srcs": attrs.list(attrs.source()),
        "_clang": attrs.exec_dep(providers = [RunInfo], default = "toolchains//:clang-ppc64"),
        # The linker that clang finds beside itself.
        "_host_flags": attrs.list(attrs.string(), default = select({
            "DEFAULT": [],
            "prelude//os:linux": ["-fuse-ld=lld"],
        })),
    },
)
