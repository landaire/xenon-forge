"""Prebuilt acceleration tools from a release archive that Buck2 downloads and
checks by SHA-256 (https://github.com/landaire/acceleration/releases).

The archive is selected by the os and cpu of the execution platform, so reach
the tools through `attrs.exec_dep`. A host that the release has no archive for
gets targets without RunInfo. The pin is a nightly release, whose tag also
names its archives (a versioned release `X.Y.Z` has the tag `vX.Y.Z`).
"""

load("@prelude//http_archive:http_archive.bzl", "http_archive_impl")
load("@prelude//rules.bzl", "clone_rule")

ACCELERATION_RELEASE = "nightly-2026-12-23-4111c2f7b424"
_RELEASE_URL = "https://github.com/landaire/acceleration/releases/download/{}/".format(ACCELERATION_RELEASE)

_TOOLS = [
    "acceleration",
    "fatxtool",
    "shadowboot",
    "xex2ool",
    "xexpansion",
    "xflash",
]

# os -> cpu -> the release archive and the directory it holds.
_HOSTS = {
    "linux": {
        "x86_64": struct(
            archive = "acceleration-{}-x86_64-unknown-linux-gnu.tar.gz".format(ACCELERATION_RELEASE),
            sha256 = "fc0548ad53c4c5b33ef4922b0ae62a4cf5b08121aad95f3d62738008539d0b28",
            strip_prefix = "acceleration",
            type = "tar.gz",
        ),
    },
    "macos": {
        "arm64": struct(
            archive = "acceleration-{}-aarch64-apple-darwin.tar.gz".format(ACCELERATION_RELEASE),
            sha256 = "ee6ba44da969dffdf6e3e733aecdca9b63247547eb4c5f534ed4a196e96010d0",
            strip_prefix = "acceleration",
            type = "tar.gz",
        ),
    },
    "windows": {
        "x86_64": struct(
            archive = "acceleration-{}-x86_64-pc-windows-msvc.zip".format(ACCELERATION_RELEASE),
            sha256 = "f60253056de5b1d7e9d9ea98d50198be94e6296cb3ec322ce96cefdebd130e31",
            strip_prefix = "acceleration",
            type = "zip",
        ),
    },
}

_ARCHES = {
    "arm64": "is_aarch64",
    "x86_64": "is_x86_64",
}

def has_acceleration_tools() -> bool:
    """Whether the release has an archive for the host that runs Buck2."""
    host = host_info()
    return any([
        getattr(host.os, "is_" + os_name) and getattr(host.arch, _ARCHES[cpu])
        for os_name, cpus in _HOSTS.items()
        for cpu in cpus
    ])

def _archive_impl(ctx: AnalysisContext) -> list[Provider]:
    # The prelude's http_archive also returns a test that only materializes the archive.
    return [p for p in http_archive_impl(ctx) if not isinstance(p, ExternalRunnerTestInfo)]

_archive = clone_rule("http_archive", impl_override = _archive_impl)

def _archive_tool_impl(ctx: AnalysisContext) -> list[Provider]:
    if ctx.attrs.archive == None:
        return [DefaultInfo()]
    directory = ctx.attrs.archive[DefaultInfo].default_outputs[0]
    executable = directory.project(ctx.attrs.executable)
    return [
        DefaultInfo(default_output = executable),
        RunInfo(args = cmd_args(executable, hidden = directory)),
    ]

_archive_tool = rule(
    impl = _archive_tool_impl,
    attrs = {
        "archive": attrs.option(attrs.dep(), default = None),
        "executable": attrs.string(),
    },
)

def acceleration_host_tools():
    for os_name, cpus in _HOSTS.items():
        for cpu, release in cpus.items():
            _archive(
                name = "acceleration-tools-{}-{}".format(os_name, cpu),
                sha256 = release.sha256,
                strip_prefix = release.strip_prefix,
                target_compatible_with = ["prelude//os:" + os_name, "prelude//cpu:" + cpu],
                type = release.type,
                urls = [_RELEASE_URL + release.archive],
            )

    archive = select({"DEFAULT": None} | {
        "prelude//os:" + os_name: select({"DEFAULT": None} | {
            "prelude//cpu:" + cpu: ":acceleration-tools-{}-{}".format(os_name, cpu)
            for cpu in cpus
        })
        for os_name, cpus in _HOSTS.items()
    })
    for tool in _TOOLS:
        _archive_tool(
            name = tool,
            archive = archive,
            executable = select({
                "DEFAULT": tool,
                "prelude//os:windows": tool + ".exe",
            }),
            visibility = ["PUBLIC"],
        )
